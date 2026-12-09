//! Commands, menu entries and notification clicks: queued through the one activation path,
//! with every refusal shown to the user (and counted) instead of dropped.

use std::fmt::Write as _;

use anyhow::Result;
use serde_json::json;
use tiny_core::notify::{Level, Notification, Source};
use tiny_core::plugin::ResultMode;

use super::super::super::App;
use super::super::super::tabs::Tab;
use crate::host::worker::{Rejection, WorkerJob};
use crate::shell::menu::PluginCall;
use crate::shell::notify_view::NeverChoices;

impl App {
    /// Sends a discrete job to `plugins[index]`: to its worker, or (bounded) to the activation
    /// it starts. A refused job never runs.
    pub(crate) fn enqueue_plugin_job(
        &mut self,
        index: usize,
        job: WorkerJob,
    ) -> Result<(), Rejection> {
        let plugin = &mut self.plugins[index];
        if let Some(worker) = &plugin.worker {
            return worker.send(job);
        }
        if !plugin.has_wasm || !plugin.is_enabled() {
            return Err(Rejection::Stopped);
        }
        plugin.pending.push(job)?;
        self.ensure_plugin_active(index);
        Ok(())
    }

    /// Queues a job a person asked for; a refusal becomes a notice.
    fn enqueue_or_report(&mut self, index: usize, job: WorkerJob) {
        let label = job.label();
        if let Err(rejection) = self.enqueue_plugin_job(index, job) {
            self.report_refused(index, &label, rejection);
        }
    }

    /// Shows that a job of `plugins[index]` did not run. One notice per plugin, replaced in
    /// place, carries the running count, so a burst does not flood the screen.
    pub(crate) fn report_refused(&mut self, index: usize, label: &str, rejection: Rejection) {
        let Some(plugin) = self.plugins.get_mut(index) else {
            return;
        };
        plugin.rejected += 1;
        let why = match rejection {
            Rejection::Busy => "is busy",
            Rejection::Stopped => "is not running",
        };
        let mut title = format!(
            "`{}` {why}: {label} did not run ({} refused in this window",
            plugin.name, plugin.rejected
        );
        if let Some(worker) = &plugin.worker {
            let stats = worker.stats();
            let _ = write!(
                title,
                "; its worker took {} jobs and ran {}",
                stats.accepted, stats.executed
            );
        }
        title.push(')');
        let notification = Notification::new(
            format!("plugin.refused.{}", plugin.id),
            title,
            Level::Warning,
            Source::Plugin(plugin.name.clone()),
        );
        let never = NeverChoices(self.store.as_deref());
        self.notifications.center.post(notification, &never);
        self.ctx.request_repaint();
    }

    pub(crate) fn plugin_context(&self) -> String {
        const MAX_CONTEXT_PATHS: usize = 1_000;
        const MAX_CONTEXT_BYTES: usize = 256 << 10;

        let mut context = format!("root={}\n", self.root.display());
        if let Some(branch) = &self.status.branch {
            let _ = writeln!(context, "branch={branch}");
        }
        let mut count = 0usize;
        let mut truncated = false;
        for (tag, iter) in [
            (
                "staged",
                Box::new(self.status.staged()) as Box<dyn Iterator<Item = _>>,
            ),
            ("changed", Box::new(self.status.unstaged())),
        ] {
            for change in iter {
                if count >= MAX_CONTEXT_PATHS || context.len() >= MAX_CONTEXT_BYTES {
                    truncated = true;
                    break;
                }
                let _ = writeln!(context, "{tag}={}", change.path.display());
                count += 1;
            }
        }
        if truncated {
            context.push_str("truncated=true\n");
        }
        context
    }

    pub(crate) fn plugin_clicked(&mut self, name: &str, key: &str, button: &str) {
        let Some(index) = self
            .plugins
            .iter()
            .position(|p| p.id == name || p.name() == name)
        else {
            return;
        };
        let plugin_id = self.plugins[index].id.clone();
        let plugin_name = self.plugins[index].name.clone();
        let stripped = crate::host::plugin_key_of(&plugin_id, key)
            .or_else(|| crate::host::plugin_key_of(&plugin_name, key));
        let Some(short_key) = stripped else {
            return;
        };
        self.enqueue_or_report(
            index,
            WorkerJob::Notification {
                plugin_name,
                key: short_key.to_owned(),
                button: button.to_owned(),
            },
        );
    }

    pub(crate) fn on_plugin_notice(&mut self, plugin: &str, result: Result<String>) {
        match result {
            Err(err) => self.notify(format!("Plugin {plugin}: {err:#}"), true),
            Ok(text) => {
                if let Some(line) = text.lines().find(|line| !line.trim().is_empty()) {
                    self.notify(format!("{plugin}: {line}"), false);
                }
            }
        }
    }

    pub(crate) fn on_plugin_result(
        &mut self,
        title: String,
        call: &PluginCall,
        result: Result<String>,
    ) {
        match result {
            Err(err) => self.fail(err),
            Ok(text) => match call.result {
                ResultMode::Tab => self.open_tab(Tab::Output { title, text }),
                ResultMode::Copy => {
                    self.ctx.copy_text(text);
                    self.notify(format!("{title}: copied its result"), false);
                }
                ResultMode::Notice => {
                    let line = text.lines().next().unwrap_or_default();
                    self.notify(format!("{title}: {line}"), false);
                }
                ResultMode::Replace => self.replace_selection(&title, call, &text),
            },
        }
    }

    pub(crate) fn run_plugin(&mut self, plugin: usize, command: String, title: String) {
        let context = self.plugin_context();
        self.emit_plugin_event(
            "action:invoked",
            None,
            Some(&command),
            json!({ "command": command }),
        );
        self.enqueue_or_report(
            plugin,
            WorkerJob::RunCommand {
                command,
                context,
                title,
            },
        );
    }

    pub(crate) fn run_plugin_item(
        &mut self,
        plugin: usize,
        command: String,
        title: String,
        call: PluginCall,
    ) {
        let mut context = self.plugin_context();
        let _ = writeln!(context, "where={}", call.place.name());
        if let Some(path) = &call.path {
            let _ = writeln!(context, "path={}", path.display());
        }
        if let (Some(line), Some(end)) = (call.line, call.end_line) {
            let _ = write!(context, "line={line}\nend_line={end}\n");
        }
        self.enqueue_or_report(
            plugin,
            WorkerJob::RunMenuItem {
                command,
                context,
                title,
                call,
            },
        );
    }
}
