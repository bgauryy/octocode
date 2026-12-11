//! One Sessions list for every kind of chat: headless CLI sessions, Tiny Agent API and ACP
//! chats of every profile, and the workspace's saved CLI conversations with their archive.
//! It reads the state each side already owns and sends each action to its owner; opening or
//! starting one never stops another.
#[cfg(any(test, feature = "scripted"))]
mod demo;
mod model;
#[cfg(test)]
mod tests;
mod view;

use model::{Row, Status, Target};
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::AgentKind;
use tiny_ui::providers;

use super::cli_chat::Outcome;
use super::mode_switch::ChatMode;
use crate::app::App;

/// The list's place in the panel and its filter.
#[derive(Default)]
pub(crate) struct AllSessions {
    pub open: bool,
    query: String,
    show_archived: bool,
}

/// What the person asked of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Open(Target),
    /// Stops the turn of an open CLI session, or of the Tiny Agent chat on show.
    Stop(Target),
    /// Closes an open CLI session's tab; its saved conversation stays in Recent.
    Close(u64),
    Archive(Target, bool),
    Delete(String),
    NewCli(Provider),
    NewAgent(String),
}

fn kind_tag(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Api => "API",
        AgentKind::Acp => "ACP",
        AgentKind::Codex => "Codex",
        AgentKind::Terminal => "CLI",
    }
}

impl App {
    /// Binds the CLI side to the workspace folder's saved conversations.
    pub(crate) fn attach_cli_history(&mut self) {
        if self.workspace_spec.is_empty() {
            return;
        }
        let folder = self.root.clone();
        self.agent
            .cli_chat
            .attach(self.store.as_ref(), &folder, &self.ctx);
    }

    /// Every row of the list, unordered.
    pub(crate) fn session_rows(&self) -> Vec<Row> {
        let mut rows = self.cli_rows();
        rows.extend(self.agent_rows());
        rows
    }

    fn cli_rows(&self) -> Vec<Row> {
        let state = &self.agent.cli_chat;
        let mut rows: Vec<Row> = state
            .sessions
            .iter()
            .filter(|s| !s.fresh())
            .map(|session| {
                let (status, detail) = if session.running() {
                    let phase = session.phase.label();
                    let words = if phase.is_empty() {
                        "Running".into()
                    } else {
                        phase
                    };
                    (Status::Running, words)
                } else {
                    match session.turns.last().map(|t| &t.outcome) {
                        Some(Outcome::Failed(_)) => (Status::Failed, "Failed".into()),
                        Some(Outcome::Stopped) => (Status::Idle, "Stopped".into()),
                        _ => (Status::Idle, "Ready".into()),
                    }
                };
                Row {
                    target: Target::Cli(session.id),
                    icon: providers::executable_icon(Some(session.provider.executable()))
                        .unwrap_or_default(),
                    title: session.title(120),
                    kind: "CLI",
                    source: session.provider.name().into(),
                    status,
                    detail,
                    updated: session.updated,
                    archived: false,
                }
            })
            .collect();
        let Some(history) = state.history.as_ref() else {
            return rows;
        };
        let open = |id: &str| {
            state
                .sessions
                .iter()
                .any(|s| s.history.as_deref() == Some(id))
        };
        rows.extend(
            history
                .entries
                .iter()
                .filter(|e| !open(&e.id))
                .map(|entry| {
                    let provider = Provider::ALL
                        .into_iter()
                        .find(|p| p.executable() == entry.provider);
                    Row {
                        target: Target::Saved(entry.id.clone()),
                        icon: providers::executable_icon(Some(&entry.provider)).unwrap_or_default(),
                        title: entry.title.clone(),
                        kind: "CLI",
                        source: provider
                            .map_or_else(|| entry.provider.clone(), |p| p.name().into()),
                        status: Status::Saved,
                        detail: format!(
                            "{} {}",
                            entry.turns.len(),
                            if entry.turns.len() == 1 {
                                "turn"
                            } else {
                                "turns"
                            }
                        ),
                        updated: entry.updated,
                        archived: entry.archived,
                    }
                }),
        );
        rows
    }

    fn agent_rows(&self) -> Vec<Row> {
        if self.restricted {
            return Vec::new();
        }
        let current = self.current_profile_name().map(str::to_owned);
        let profile = current
            .as_deref()
            .and_then(|name| self.config.agent.profiles.get(name));
        let icon = profile
            .and_then(super::provider_icons::profile_icon)
            .unwrap_or_default();
        let kind = profile.map_or("ACP", |p| kind_tag(p.kind));
        let source = current.clone().unwrap_or_else(|| "Agent".into());
        let row = |target, title: String, words: &str| Row {
            target,
            icon,
            title,
            kind,
            source: source.clone(),
            status: model::agent_status(words),
            detail: words.into(),
            updated: 0,
            archived: false,
        };
        let mut rows = Vec::new();
        if let Some((title, words)) = self.shown_chat() {
            let target = Target::Agent {
                profile: None,
                generation: None,
            };
            rows.push(row(target, title, words));
        }
        for chat in self.open_chat_choices() {
            let target = Target::Agent {
                profile: None,
                generation: Some(chat.generation),
            };
            rows.push(row(target, chat.title, chat.status));
        }
        // Shown before connecting too: opening it connects, then lists the saved chats.
        if self.structured_profile_selected() {
            let mut link = row(Target::AgentHistory, format!("{source} chat history"), "");
            link.status = Status::Saved;
            link.detail = "Saved by the agent".into();
            rows.push(link);
        }
        for chat in self.other_profile_chats() {
            let other = self.config.agent.profiles.get(&chat.profile);
            rows.push(Row {
                target: Target::Agent {
                    profile: Some(chat.profile.clone()),
                    generation: chat.generation,
                },
                icon: other
                    .and_then(super::provider_icons::profile_icon)
                    .unwrap_or_default(),
                title: chat.title,
                kind: other.map_or("ACP", |p| kind_tag(p.kind)),
                source: chat.profile,
                status: model::agent_status(chat.status),
                detail: chat.status.into(),
                updated: 0,
                archived: false,
            });
        }
        rows
    }

    /// Runs one action of the list. Opening a row shows its side of the panel and closes
    /// the list; nothing else is stopped or started.
    pub(crate) fn apply_session_action(&mut self, action: Action) {
        match action {
            Action::Open(target) => self.open_session_target(target),
            Action::Stop(Target::Cli(id)) => {
                if let Some(session) = self.cli_session_mut(id) {
                    session.stop();
                }
            }
            Action::Stop(Target::Agent {
                profile: None,
                generation: None,
            }) => {
                self.cancel_active_acp();
            }
            Action::Close(id) => {
                let state = &mut self.agent.cli_chat;
                if let Some(at) = state.sessions.iter().position(|s| s.id == id)
                    && !state.sessions[at].running()
                {
                    state.close(at);
                }
            }
            Action::Archive(Target::Saved(id), archived) => {
                self.agent.cli_chat.archive_entry(&id, archived);
            }
            Action::Archive(Target::Cli(id), _) => self.archive_open_cli(id),
            Action::Delete(id) => self.agent.cli_chat.delete_entry(&id),
            Action::NewCli(provider) => {
                self.agent.cli_chat.new_session(provider);
                self.agent.all_sessions.open = false;
                self.open_cli_chat();
            }
            Action::NewAgent(profile) => {
                self.new_agent_session(&profile);
                self.agent.all_sessions.open = false;
            }
            Action::Stop(_) | Action::Archive(..) => {}
        }
    }

    fn cli_session_mut(&mut self, id: u64) -> Option<&mut super::cli_chat::Session> {
        self.agent.cli_chat.sessions.iter_mut().find(|s| s.id == id)
    }

    fn archive_open_cli(&mut self, id: u64) {
        let state = &mut self.agent.cli_chat;
        let Some(at) = state.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        if state.sessions[at].running() {
            return;
        }
        if state.sessions[at].history.is_none() {
            state.record(at);
        }
        if let Some(entry) = state.sessions[at].history.clone()
            && state
                .history
                .as_ref()
                .is_some_and(|h| h.entry(&entry).is_some())
        {
            state.archive_entry(&entry, true);
        } else {
            self.notify("This conversation could not be saved for archiving.", false);
        }
    }

    fn open_session_target(&mut self, target: Target) {
        match target {
            Target::Cli(id) => {
                let found = self.agent.cli_chat.sessions.iter().position(|s| s.id == id);
                let Some(at) = found else {
                    self.notify("This CLI session is no longer open.", false);
                    return;
                };
                self.agent.cli_chat.active = at;
                self.open_cli_chat();
            }
            Target::Saved(id) => {
                let state = &mut self.agent.cli_chat;
                let archived = state
                    .history
                    .as_ref()
                    .and_then(|h| h.entry(&id))
                    .is_some_and(|e| e.archived);
                if !state.reopen(&id) {
                    self.notify(
                        "Every CLI session is running; stop one to open another.",
                        false,
                    );
                    return;
                }
                if archived {
                    state.archive_entry(&id, false);
                }
                self.open_cli_chat();
            }
            Target::Agent {
                profile,
                generation,
            } => {
                // A refused switch has said why; the list stays open on the same rows.
                let shown = match (profile, generation) {
                    (Some(profile), generation) => self.open_profile_chat(&profile, generation),
                    (None, Some(generation)) => {
                        self.restore_parallel_chat(generation);
                        self.agent.acp.connection_id == generation
                    }
                    (None, None) => true,
                };
                if !shown {
                    return;
                }
                self.show_tiny_agent();
            }
            Target::AgentHistory => {
                self.show_tiny_agent();
                if self.agent.acp.client.is_none() {
                    self.open_agent();
                }
                self.agent.acp.browser.open = Some(true);
            }
        }
        self.agent.all_sessions.open = false;
    }

    pub(in crate::agent) fn show_tiny_agent(&mut self) {
        self.set_chat_mode(ChatMode::TinyAgent);
        self.agent.tab = super::AgentTab::Chat;
    }
}
