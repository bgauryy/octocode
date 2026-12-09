//! Installs and uninstalls change plugin folders off the UI thread, one at a time per plugin.
//! While a plugin's files change, its instance is retired and no activation starts; the
//! rediscovery that follows replaces it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::Result;
use tiny_core::config::Store;
use tiny_core::plugin::package::{StagedInstall, uninstall_plugin};

use super::super::App;
use super::super::msg::Msg;
use crate::host::triggers::build_grant;

/// A change to one plugin's installed files.
pub(crate) enum UpdateJob {
    /// Moves a verified staged package into place and approves it.
    Commit(Box<StagedInstall>),
    /// Moves the plugin to the trash, revokes its grant and optionally its data.
    Uninstall { purge_data: bool },
}

/// The plugins whose files are changing, and the changes waiting behind them.
#[derive(Default)]
pub(crate) struct Updates {
    running: HashSet<String>,
    waiting: HashMap<String, VecDeque<UpdateJob>>,
    pub(crate) last_stamp: u128,
    /// Agent calls that wait for a rediscovery in flight, so they see the plugins as they are.
    pub(crate) after_rescan: Vec<crate::agent::Call>,
}

/// What an update did, for the UI thread.
pub(crate) struct Updated {
    id: String,
    /// "Installed `Radar` v1.0.0", "Uninstalled `radar`".
    done: String,
    result: Result<()>,
    /// The files changed but the store did not record it (grant, data purge).
    store_problems: Vec<String>,
}

impl App {
    /// Starts `job` for plugin `id`, or queues it behind the change of `id` already running.
    pub(super) fn queue_plugin_update(&mut self, id: String, job: UpdateJob) {
        if self.plugin_updates.running.contains(&id) {
            self.notify(
                format!("`{id}` is already being changed; this change runs after it"),
                false,
            );
            self.plugin_updates
                .waiting
                .entry(id)
                .or_default()
                .push_back(job);
            return;
        }
        self.start_plugin_update(id, job);
    }

    fn start_plugin_update(&mut self, id: String, job: UpdateJob) {
        if let Some(plugin) = self.plugins.iter_mut().find(|p| p.id == id) {
            let carried = plugin.retire();
            plugin.reload_requested = true;
            // Work queued for an upgraded plugin waits for the new version.
            if matches!(job, UpdateJob::Commit(_)) {
                plugin.pending = carried;
            }
        }
        self.plugin_updates.running.insert(id.clone());
        let plugins_dir = self.plugins_dir();
        let trash = self.trash_dir();
        let store = self.store.clone();
        self.spawn(move || {
            let updated = run_update(id, job, &plugins_dir, &trash, store.as_deref());
            Msg::PluginUpdated(Box::new(updated))
        });
    }

    pub(crate) fn on_plugin_updated(&mut self, updated: Updated) {
        let Updated {
            id,
            done,
            result,
            store_problems,
        } = updated;
        self.plugin_updates.running.remove(&id);
        match result {
            Ok(()) => {
                self.notify(done, false);
                self.plugin_install_input.clear();
            }
            Err(err) => self.fail(err),
        }
        for problem in store_problems {
            self.notify(problem, true);
        }
        self.load_plugins();
        let next = self
            .plugin_updates
            .waiting
            .get_mut(&id)
            .and_then(VecDeque::pop_front);
        if self
            .plugin_updates
            .waiting
            .get(&id)
            .is_some_and(VecDeque::is_empty)
        {
            self.plugin_updates.waiting.remove(&id);
        }
        if let Some(job) = next {
            self.start_plugin_update(id, job);
        }
    }
}

/// Runs on a background thread: the file change, then the store records that go with it.
fn run_update(
    id: String,
    job: UpdateJob,
    plugins_dir: &Path,
    trash: &Path,
    store: Option<&Store>,
) -> Updated {
    let mut store_problems = Vec::new();
    match job {
        UpdateJob::Commit(staged) => {
            let manifest = staged.manifest.clone();
            let trust = staged.trust.clone();
            let manifest_sha = staged.manifest_sha256.clone();
            let needs_grant =
                !manifest.permissions.is_empty() || !manifest.host_permissions.is_empty();
            let result = staged.commit(plugins_dir).map(|_| ());
            if result.is_ok() {
                match store {
                    Some(store) => {
                        let grant = build_grant(&manifest, &trust, &manifest_sha, true);
                        if let Err(err) = store.set_plugin_grant(&manifest.id, &grant) {
                            store_problems.push(format!(
                                "Installed `{}`, but its approval was not saved ({err}); it will ask for \
                                 approval again",
                                manifest.name
                            ));
                        }
                    }
                    None if needs_grant => {
                        store_problems.push(format!(
                            "Installed `{}`, but the state store is unavailable so its approval \
                             was not saved",
                            manifest.name
                        ));
                    }
                    None => {}
                }
            }
            Updated {
                id,
                done: format!("Installed `{}` v{}", manifest.name, manifest.version),
                result,
                store_problems,
            }
        }
        UpdateJob::Uninstall { purge_data } => {
            let pkg_exists = std::fs::symlink_metadata(plugins_dir.join(&id)).is_ok();
            let result = if pkg_exists || !purge_data {
                uninstall_plugin(
                    plugins_dir,
                    if purge_data { None } else { Some(trash) },
                    &id,
                )
                .map(|_| ())
            } else {
                Ok(())
            };
            if result.is_ok() {
                if purge_data {
                    let _ = crate::host::cli::purge_trashed_plugin_copies(trash, &id);
                }
                match store {
                    Some(store) => {
                        if let Err(err) = store.remove_plugin_grant(&id) {
                            store_problems.push(format!(
                                "Uninstalled `{id}`, but its approval was not removed ({err})"
                            ));
                        }
                        if purge_data && let Err(err) = store.plugin_clear_all(&id) {
                            store_problems.push(format!(
                                "Uninstalled `{id}`, but its stored data was not removed ({err})"
                            ));
                        }
                    }
                    None => {
                        store_problems.push(format!(
                            "Uninstalled `{id}`, but the state store is unavailable so its \
                             approval/data was not removed"
                        ));
                    }
                }
            }
            Updated {
                done: format!("Uninstalled `{id}`"),
                id,
                result,
                store_problems,
            }
        }
    }
}

#[cfg(test)]
impl Updates {
    /// Changes of `id` waiting behind the running one.
    pub(crate) fn queued(&self, id: &str) -> usize {
        self.waiting.get(id).map_or(0, VecDeque::len)
    }
}
