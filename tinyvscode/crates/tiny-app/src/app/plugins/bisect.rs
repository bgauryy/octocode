//! `Help: Start Extension Bisect` (`PluginBisect`): pinpoints a misbehaving or slow plugin in
//! `O(log2 N)` steps by toggling halves of the active plugin set ephemerally in memory and
//! persisting `Disabled` in `Store` only once a single culprit is confirmed.

use crate::host::triggers::PluginRuntimeState;

use super::App;

#[derive(Debug, Clone)]
pub struct PluginBisect {
    /// Plugins that were enabled before bisect began (restored on cancel, or minus culprit on finish).
    pub original_enabled: Vec<String>,
    /// Suspect plugin IDs still under consideration.
    pub candidates: Vec<String>,
    /// Subset currently enabled for the user to test in this step.
    pub active_batch: Vec<String>,
    /// 1-based step counter.
    pub step: usize,
    /// Pinpointed culprit plugin ID once `candidates.len() == 1`.
    pub culprit: Option<String>,
}

impl PluginBisect {
    pub fn start(enabled_ids: Vec<String>) -> Result<Self, &'static str> {
        if enabled_ids.is_empty() {
            return Err("No enabled plugins to bisect");
        }
        if enabled_ids.len() == 1 {
            return Err(
                "Only 1 plugin is enabled — disable it directly in the Plugins view to test",
            );
        }
        let mid = enabled_ids.len() / 2;
        let active_batch = enabled_ids[..mid].to_vec();
        Ok(Self {
            original_enabled: enabled_ids.clone(),
            candidates: enabled_ids,
            active_batch,
            step: 1,
            culprit: None,
        })
    }

    /// Advances the binary search based on whether the issue reproduced (`bad == true`) or not (`bad == false`).
    pub fn record(&mut self, bad: bool) {
        if self.culprit.is_some() {
            return;
        }
        if bad {
            self.candidates = self.active_batch.clone();
        } else {
            self.candidates.retain(|id| !self.active_batch.contains(id));
        }
        if self.candidates.len() <= 1 {
            self.culprit = self.candidates.first().cloned();
            self.active_batch.clear();
            return;
        }
        self.step += 1;
        let mid = self.candidates.len() / 2;
        self.active_batch = self.candidates[..mid].to_vec();
    }
}

impl App {
    pub(crate) fn start_plugin_bisect(&mut self) {
        let enabled: Vec<String> = self
            .plugins
            .iter()
            .filter(|p| p.is_enabled())
            .map(|p| p.id.clone())
            .collect();
        match PluginBisect::start(enabled) {
            Ok(bisect) => {
                let batch = bisect.active_batch.clone();
                let total = bisect.candidates.len();
                self.bisect = Some(bisect);
                self.apply_bisect_enabled_set(&batch);
                self.notify(
                    format!(
                        "Extension Bisect Step 1 ({total} suspects): testing {} enabled plugin(s)",
                        batch.len()
                    ),
                    false,
                );
            }
            Err(msg) => self.notify(msg, true),
        }
    }

    pub(crate) fn step_plugin_bisect(&mut self, bad: bool) {
        let Some(mut bisect) = self.bisect.take() else {
            return;
        };
        bisect.record(bad);
        if let Some(culprit) = bisect.culprit.clone() {
            let keep: Vec<String> = bisect
                .original_enabled
                .iter()
                .filter(|id| **id != culprit)
                .cloned()
                .collect();
            self.apply_bisect_enabled_set(&keep);
            self.set_plugin_enabled(&culprit, false);
            self.notify(
                format!(
                    "Extension Bisect found culprit '{culprit}' and disabled it ({} other plugin(s) restored)",
                    keep.len()
                ),
                false,
            );
        } else {
            let batch = bisect.active_batch.clone();
            let step = bisect.step;
            let rem = bisect.candidates.len();
            self.bisect = Some(bisect);
            self.apply_bisect_enabled_set(&batch);
            self.notify(
                format!(
                    "Extension Bisect Step {step} ({rem} suspects left): testing {} plugin(s)",
                    batch.len()
                ),
                false,
            );
        }
    }

    pub(crate) fn stop_plugin_bisect(&mut self) {
        if let Some(bisect) = self.bisect.take() {
            self.apply_bisect_enabled_set(&bisect.original_enabled);
            self.notify(
                "Extension Bisect cancelled — restored original plugins",
                false,
            );
        }
    }

    /// Restores original plugins' in-memory states and `.agent-tools.json` when the window closes
    /// mid-bisect without spawning new Wasm workers during shutdown.
    pub(crate) fn restore_abandoned_bisect_on_exit(&mut self) {
        let Some(bisect) = self.bisect.take() else {
            return;
        };
        for plugin in &mut self.plugins {
            if bisect.original_enabled.contains(&plugin.id) && !plugin.is_enabled() {
                plugin.state = if plugin.has_wasm {
                    PluginRuntimeState::PendingTrigger
                } else {
                    PluginRuntimeState::Active
                };
            }
        }
        self.sync_agent_tools_index();
    }

    pub(super) fn reapply_active_bisect(&mut self) {
        if let Some(batch) = self
            .bisect
            .as_ref()
            .filter(|b| b.culprit.is_none())
            .map(|b| b.active_batch.clone())
        {
            self.apply_bisect_enabled_set(&batch);
        }
    }

    /// Toggles trial plugin states in memory without mutating persistent `PLUGIN_GRANTS` in `Store`,
    /// so closing or crashing mid-bisect never leaves innocent plugins permanently disabled.
    fn apply_bisect_enabled_set(&mut self, wanted_enabled: &[String]) {
        let ids: Vec<(String, bool)> = self
            .plugins
            .iter()
            .map(|p| (p.id.clone(), wanted_enabled.contains(&p.id)))
            .collect();
        for (id, should_enable) in ids {
            let Some(index) = self.plugins.iter().position(|p| p.id == id) else {
                continue;
            };
            let currently_on = self.plugins[index].is_enabled();
            if currently_on == should_enable {
                continue;
            }
            if should_enable {
                self.plugins[index].state = if self.plugins[index].has_wasm {
                    PluginRuntimeState::PendingTrigger
                } else {
                    PluginRuntimeState::Active
                };
                self.ensure_plugin_active(index);
            } else {
                drop(self.plugins[index].retire());
                self.plugins[index].state = PluginRuntimeState::Disabled;
                if self
                    .active_rail_plugin
                    .as_ref()
                    .is_some_and(|(pid, _)| pid == &id)
                {
                    self.active_rail_plugin = None;
                }
                self.clear_plugin_diagnostics(&id);
            }
        }
        self.rebuild_plugin_contributions();
        self.sync_agent_tools_index();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bisect_pinpoints_single_culprit_in_logarithmic_steps() {
        let plugins: Vec<String> = (1..=7).map(|i| format!("ext-{i}")).collect();
        let culprit = "ext-5";
        let mut bisect = PluginBisect::start(plugins).unwrap();
        let mut steps = 0usize;
        while bisect.culprit.is_none() {
            steps += 1;
            let bad = bisect.active_batch.iter().any(|id| id == culprit);
            bisect.record(bad);
            assert!(steps <= 4);
        }
        assert_eq!(bisect.culprit.as_deref(), Some("ext-5"));
    }
}
