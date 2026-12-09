//! Filtered `[[on]]` event bus and lazy file/language `[[trigger]]` activation.

use std::path::Path;

use serde_json::{Value, json};
use tiny_core::plugin::Permission;

use super::super::App;
use super::super::tabs::Tab;
use crate::host::triggers::matches_file_trigger;
use crate::host::worker::WorkerJob;

const COALESCED_EVENTS: &[&str] = &[
    "editor:active-changed",
    "editor:selection-changed",
    "git:status-changed",
];

impl App {
    /// Emits a workspace/editor/git/UI event to enabled plugins whose `[[on]]` filters match,
    /// and lazily activates `PendingTrigger` plugins whose `language` or `file_glob` triggers match.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers construct inline json!({}) event payloads across app modules"
    )]
    pub(crate) fn emit_plugin_event(
        &mut self,
        event: &str,
        rel_path: Option<&str>,
        command_id: Option<&str>,
        payload: Value,
    ) {
        if let Some(path) = rel_path
            && matches!(event, "file:opened" | "editor:active-changed")
        {
            for index in 0..self.plugins.len() {
                let should_wake = {
                    let p = &self.plugins[index];
                    p.is_enabled()
                        && p.worker.is_none()
                        && p.has_wasm
                        && matches_file_trigger(&p.manifest, path)
                };
                if should_wake {
                    self.ensure_plugin_active(index);
                }
            }
        }

        let is_coalesced = COALESCED_EVENTS.contains(&event);
        let mut payload_json: Option<String> = None;

        for index in 0..self.plugins.len() {
            let matches = {
                let p = &self.plugins[index];
                p.is_enabled()
                    && p.has_wasm
                    && (p.manifest.permissions.contains(&Permission::Events)
                        || event.starts_with("ui:"))
                    && (event == "ui:view-action"
                        || event == "ui:form-submitted"
                        || p.manifest
                            .subscriptions
                            .iter()
                            .any(|sub| sub.matches(event, rel_path, command_id)))
            };
            if !matches {
                continue;
            }
            let encoded = payload_json
                .get_or_insert_with(|| payload.to_string())
                .clone();
            if is_coalesced {
                let plugin = &mut self.plugins[index];
                match &plugin.worker {
                    Some(worker) => worker.send_coalesced(event, encoded),
                    // Latest wins until the plugin starts; a snapshot alone does not start it.
                    None => plugin.pending.snapshot(event, encoded),
                }
            } else {
                let job = WorkerJob::Event {
                    kind: event.to_owned(),
                    payload_json: encoded,
                };
                if let Err(rejection) = self.enqueue_plugin_job(index, job) {
                    self.report_refused(index, &format!("event {event}"), rejection);
                }
            }
        }
    }

    /// Emits a direct UI event (`ui:view-action`, `ui:form-submitted`) to one target plugin;
    /// `false` (after a notice) when it was refused.
    pub(crate) fn send_plugin_ui_event(
        &mut self,
        plugin_id: &str,
        event: &str,
        payload: &Value,
    ) -> bool {
        let Some(index) = self.plugins.iter().position(|p| p.id == plugin_id) else {
            return false;
        };
        let job = WorkerJob::Event {
            kind: event.to_owned(),
            payload_json: payload.to_string(),
        };
        match self.enqueue_plugin_job(index, job) {
            Ok(()) => true,
            Err(rejection) => {
                self.report_refused(index, &format!("event {event}"), rejection);
                false
            }
        }
    }

    /// Relative POSIX path inside `self.root`, if `full` is under `self.root`.
    pub(crate) fn rel_posix(&self, full: &Path) -> Option<String> {
        crate::editor::fileops::relative_to(&self.root, full)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    }

    /// Tracks active-tab and cursor changes per frame and emits coalesced `editor:active-changed`
    /// / `editor:selection-changed` snapshots only when they actually change.
    pub(crate) fn poll_editor_plugin_snapshots(&mut self) {
        let current_ref = match self.tabs.get(self.active_tab) {
            Some(Tab::Editor(ed)) => Some((ed.path.as_path(), ed.cursor)),
            _ => None,
        };
        let prev_ref = self
            .last_plugin_active
            .as_ref()
            .map(|(p, c)| (p.as_path(), *c));
        if current_ref == prev_ref {
            return;
        }
        let current = current_ref.map(|(p, c)| (p.to_path_buf(), c));
        let prev_path = prev_ref.map(|(p, _)| p);
        let curr_path = current_ref.map(|(p, _)| p);
        if curr_path != prev_path {
            let rel = curr_path.and_then(|p| self.rel_posix(p));
            self.emit_plugin_event(
                "editor:active-changed",
                rel.as_deref(),
                None,
                json!({ "path": rel }),
            );
        } else if let Some((path, cursor)) = current_ref {
            let rel = self.rel_posix(path);
            self.emit_plugin_event(
                "editor:selection-changed",
                rel.as_deref(),
                None,
                json!({ "path": rel, "cursor": cursor }),
            );
        }
        self.last_plugin_active = current;
    }
}
