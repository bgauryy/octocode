//! Workspace-scoped LSP notices, progress and asynchronous user decisions.
use super::{App, tabs::Tab};
use crate::shell::notify_view::NeverChoices;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use tiny_core::lsp::{EventInbox, ServerEvent};
use tiny_core::notify::{Level, Notification, Progress, Source};

pub(crate) struct PendingAction {
    generation: u64,
    event: ServerEvent,
    revisions: HashMap<PathBuf, u64>,
}

impl App {
    pub(super) fn server_event_handler(&self, generation: u64) -> tiny_core::lsp::OnServerEvent {
        let inbox = EventInbox::default();
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::sync::Arc::new(move |event| {
            if inbox.push(event) {
                let _ = tx.send(super::Msg::LspEvents(generation, inbox.clone()));
                ctx.request_repaint();
            }
        })
    }

    pub(super) fn on_server_events(&mut self, generation: u64, inbox: &EventInbox) {
        let (events, dropped) = inbox.drain();
        if !self.lsp.is_current(generation) {
            return;
        }
        if dropped > 0 {
            self.notify(
                format!("Language server output overflow: {dropped} events discarded"),
                true,
            );
        }
        for event in events {
            self.on_server_event(generation, event);
        }
    }

    fn on_server_event(&mut self, generation: u64, mut event: ServerEvent) {
        let params = &event.params;
        let text = params
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Language server request");
        let level = match params.get("type").and_then(Value::as_u64) {
            Some(1) => Level::Error,
            Some(2) => Level::Warning,
            _ => Level::Info,
        };
        if event.method == "workspace/semanticTokens/refresh" {
            for tab in &mut self.tabs {
                if let Tab::Editor(ed) = tab
                    && self
                        .lsp
                        .documents
                        .get(&ed.path)
                        .and_then(|s| self.lsp.running.get(s))
                        .is_some_and(|s| s.generation == generation)
                {
                    ed.view.lsp.semantic.refresh();
                }
            }
            if let Some(reply) = event.reply.take() {
                reply.answer(Value::Null);
            }
            return;
        }
        if event.method == "$/progress" {
            self.server_progress(generation, params, event.cancel.take());
            return;
        }
        self.lsp.event_serial = self.lsp.event_serial.wrapping_add(1);
        let key = format!("lsp.event.{generation}.{}", self.lsp.event_serial);
        let mut notice = Notification::new(&key, text, level, Source::Lsp);
        if event.reply.is_some() {
            // Use the center's own history capacity as the pending interaction budget.
            if self.lsp.actions.len() >= self.notifications.center.limits().history {
                return;
            }
            notice = notice.sticky();
            match event.method.as_str() {
                "window/showMessageRequest" => {
                    if let Some(actions) = params.get("actions").and_then(Value::as_array) {
                        for (index, action) in actions.iter().enumerate() {
                            if let Some(title) = action.get("title").and_then(Value::as_str) {
                                notice = notice.button(index.to_string(), title, index == 0);
                            }
                        }
                    }
                }
                "workspace/applyEdit" => {
                    notice.title = "Language server requests workspace edits".into();
                    notice = notice
                        .body(
                            params
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or("Apply text edits in trusted workspace files?"),
                        )
                        .button("apply", "Apply edits", true);
                }
                "window/showDocument" => {
                    notice.title = "Language server requests opening a file".into();
                    notice = notice
                        .body(
                            params
                                .get("uri")
                                .and_then(Value::as_str)
                                .unwrap_or("Invalid URI"),
                        )
                        .button("open", "Open file", true);
                }
                _ => return,
            }
            notice = notice.button("dismiss", "Dismiss", false);
            let revisions = self
                .tabs
                .iter()
                .filter_map(|tab| match tab {
                    Tab::Editor(ed) => Some((ed.path.clone(), ed.revision)),
                    _ => None,
                })
                .collect();
            self.lsp.actions.insert(
                key.clone(),
                PendingAction {
                    generation,
                    event,
                    revisions,
                },
            );
        } else if event.method == "window/logMessage" {
            self.notifications
                .center
                .record(notice, &NeverChoices(self.store.as_deref()));
            return;
        }
        self.post_notification(notice);
    }

    fn server_progress(
        &mut self,
        generation: u64,
        params: &Value,
        cancel: Option<tiny_core::lsp::ProgressCancel>,
    ) {
        let Some(token) = params
            .get("token")
            .filter(|t| t.is_string() || t.is_number())
        else {
            return;
        };
        let key = format!("lsp.progress.{generation}.{token}");
        let value = &params["value"];
        let kind = value["kind"].as_str().unwrap_or("");
        if kind == "end" {
            self.lsp.progress.remove(&key);
            self.lsp.progress_cancel.remove(&key);
            self.notifications.center.dismiss(&key);
            return;
        }
        if !matches!(kind, "begin" | "report") {
            return;
        }
        let title = value["title"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| self.lsp.progress.get(&key).cloned())
            .unwrap_or_else(|| "Language server working".into());
        if self.lsp.progress.len() >= self.notifications.center.limits().history
            && !self.lsp.progress.contains_key(&key)
        {
            return;
        }
        self.lsp.progress.insert(key.clone(), title.clone());
        let line = value["message"].as_str().unwrap_or("").to_owned();
        let progress = value["percentage"].as_u64().map_or_else(
            || Progress::Indeterminate { line: line.clone() },
            |done| Progress::Fraction {
                done: done.min(100),
                total: 100,
                line: line.clone(),
            },
        );
        let mut notice =
            Notification::new(&key, title, Level::Info, Source::Lsp).progress(progress);
        if value["cancellable"] == false {
            self.lsp.progress_cancel.remove(&key);
        }
        if value["cancellable"] == true
            && let Some(cancel) = cancel
        {
            self.lsp.progress_cancel.insert(key.clone(), cancel);
        }
        if self.lsp.progress_cancel.contains_key(&key) {
            notice = notice.button("cancel", "Cancel", true);
        }
        self.post_notification(notice);
    }

    pub(super) fn answer_server_action(&mut self, key: &str, button: Option<&str>) -> bool {
        if self.lsp.progress.contains_key(key) {
            if button == Some("cancel")
                && let Some(cancel) = self.lsp.progress_cancel.remove(key)
            {
                cancel.cancel();
            }
            return true;
        }
        let Some(mut pending) = self.lsp.actions.remove(key) else {
            return false;
        };
        if !self.lsp.is_current(pending.generation) {
            return true;
        }
        let Some(reply) = pending.event.reply.take() else {
            return true;
        };
        let params = &pending.event.params;
        match (pending.event.method.as_str(), button) {
            ("window/showMessageRequest", Some(button)) => {
                let choice = button
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| params.get("actions")?.as_array()?.get(i))
                    .cloned()
                    .unwrap_or(Value::Null);
                reply.answer(choice);
            }
            ("window/showDocument", Some("open")) => {
                self.open_server_document(pending.generation, params, reply);
            }
            ("workspace/applyEdit", Some("apply")) => {
                let Some(edit) =
                    tiny_core::lsp::features::refactor::workspace_edit_of(&params["edit"])
                else {
                    return true;
                };
                let changed = edit.changes.iter().any(|(path, _)| {
                    pending.revisions.get(path).is_some_and(|before| {
                        super::tabs::editor_ref(&self.tabs, path)
                            .is_none_or(|ed| ed.revision != *before)
                    })
                });
                let versioned =
                    !self.server_edit_versions_match(pending.generation, &params["edit"]);
                if changed || versioned {
                    reply.answer(json!({"applied":false,"failureReason":"Document version changed; request fresh edits"}));
                } else {
                    self.apply_server_workspace_edit(edit, reply);
                }
            }
            _ => {}
        }
        true
    }

    fn server_edit_versions_match(&self, generation: u64, edit: &Value) -> bool {
        edit["documentChanges"].as_array().is_none_or(|changes| {
            changes.iter().all(|change| {
                let document = &change["textDocument"];
                if document["version"].is_null() {
                    return true;
                }
                let Some(version) = document["version"]
                    .as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                else {
                    return false;
                };
                let Some(path) = document["uri"].as_str().and_then(tiny_core::lsp::path_of) else {
                    return false;
                };
                self.lsp
                    .synced
                    .get(&path)
                    .is_some_and(|(owner, revision, known)| {
                        *owner == generation
                            && *known == version
                            && super::tabs::editor_ref(&self.tabs, &path)
                                .is_some_and(|ed| ed.revision == *revision)
                    })
            })
        })
    }

    pub(super) fn clear_server_events(&mut self, generation: u64) {
        let keys: Vec<String> = self
            .lsp
            .actions
            .iter()
            .filter(|(_, p)| p.generation == generation)
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.lsp.actions.remove(&key);
            self.notifications.center.dismiss(&key);
        }
        let prefix = format!("lsp.progress.{generation}.");
        let keys: Vec<String> = self
            .lsp
            .progress
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        for key in keys {
            self.lsp.progress.remove(&key);
            self.lsp.progress_cancel.remove(&key);
            self.notifications.center.dismiss(&key);
        }
        self.lsp
            .navigation
            .retain(|pending| pending.generation != generation);
        self.lsp
            .synced
            .retain(|_, (owner, _, _)| *owner != generation);
    }
}

#[cfg(test)]
mod tests;
