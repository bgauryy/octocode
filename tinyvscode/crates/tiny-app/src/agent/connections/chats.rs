//! Independent root chats retain their live transports when another chat is selected.
use crate::agent::acp::{AcpPhase, AcpSession, ChatEntry};
use crate::agent::sessions_view::OpenChat;
use crate::app::App;

impl App {
    pub(in crate::agent) fn parallel_chat_navigation(&self) -> bool {
        self.agent.acp.active_slot == 0
            && !self.restricted
            && self.agent.acp.session_id.is_some()
            && matches!(self.agent.acp.phase, AcpPhase::Idle | AcpPhase::Busy)
    }

    pub(in crate::agent) fn navigate_parallel_chat(&mut self, target: Option<&str>) -> bool {
        if !self.parallel_chat_navigation() {
            return false;
        }
        if target == self.agent.acp.session_id.as_deref() {
            return true;
        }
        let namespace = self.agent_session_key();
        let old_generation = self.agent.acp.connection_id;
        let wanted = target.and_then(|id| {
            let mut matches = self
                .agent
                .connections
                .parked_chats
                .iter()
                .filter(|(key, chat)| key.0 == namespace && chat.session_id.as_deref() == Some(id));
            let (key, _) = matches.next()?;
            matches.next().is_none().then(|| key.clone())
        });
        let retained = wanted
            .as_ref()
            .and_then(|key| self.agent.connections.parked_chats.remove(key));
        let launch = if retained.is_none() {
            match self.agent_launch() {
                Ok(launch) => Some(launch),
                Err(error) => {
                    self.fail(error);
                    return true;
                }
            }
        } else {
            None
        };
        let mut next = retained.unwrap_or_else(|| {
            let mut chat = AcpSession::default();
            chat.fresh_session = target.is_none();
            chat.session_id = target.map(str::to_owned);
            chat.sessions.clone_from(&self.agent.acp.sessions);
            chat
        });
        next.browser.follow_navigation(&self.agent.acp.browser);
        next.focus_input = true;
        let previous = std::mem::replace(&mut self.agent.acp, next);
        let previous_key = (namespace, old_generation);
        self.agent
            .connections
            .parked_chats
            .insert(previous_key.clone(), previous);
        if let Some(launch) = launch {
            self.ensure_acp_started(launch);
            if self.agent.acp.client.is_none() {
                // Failed spawn must not strand the running conversation or its decisions.
                if let Some(previous) = self.agent.connections.parked_chats.remove(&previous_key) {
                    self.agent.acp = previous;
                }
                return true;
            }
        } else {
            self.remember_selected_chat();
        }
        self.drain_worktree_acp_events();
        true
    }

    pub(in crate::agent) fn restore_parallel_chat(&mut self, generation: u64) {
        if self.restricted || self.agent.acp.active_slot != 0 {
            return;
        }
        let namespace = self.agent_session_key();
        let key = (namespace.clone(), generation);
        let Some(mut next) = self.agent.connections.parked_chats.remove(&key) else {
            return;
        };
        next.browser.follow_navigation(&self.agent.acp.browser);
        let old_generation = self.agent.acp.connection_id;
        let previous = std::mem::replace(&mut self.agent.acp, next);
        self.agent
            .connections
            .parked_chats
            .insert((namespace, old_generation), previous);
        self.remember_selected_chat();
        self.drain_worktree_acp_events();
        self.agent.acp.focus_input = true;
    }

    fn remember_selected_chat(&mut self) {
        if matches!(
            self.agent.acp.phase,
            AcpPhase::Idle
                | AcpPhase::Busy
                | AcpPhase::Cancelling
                | AcpPhase::Compacting
                | AcpPhase::Configuring
        ) && let Some(id) = self.agent.acp.session_id.clone()
        {
            self.remember_chat(&id);
        }
    }

    pub(in crate::agent) fn remember_chat(&mut self, session_id: &str) {
        if !self.agent.connections.processing_parked_chat
            && let Some(store) = &self.store
            && let Err(error) = store.set_choice(&self.agent_session_key(), Some(session_id))
        {
            self.notify(
                format!("Could not remember the last open chat. {error}"),
                true,
            );
        }
    }

    pub(super) fn parked_chat_key(&self, generation: u64) -> Option<(String, u64)> {
        self.agent
            .connections
            .parked_chats
            .iter()
            .find(|(_, session)| session.connection_id == generation)
            .map(|(key, _)| key.clone())
    }

    pub(super) fn with_parked_chat(&mut self, key: &(String, u64), work: impl FnOnce(&mut App)) {
        let Some(parked) = self.agent.connections.parked_chats.remove(key) else {
            return;
        };
        let current = std::mem::replace(&mut self.agent.acp, parked);
        let previous = std::mem::replace(&mut self.agent.connections.processing_parked_chat, true);
        work(self);
        self.agent.connections.processing_parked_chat = previous;
        let parked = std::mem::replace(&mut self.agent.acp, current);
        self.agent
            .connections
            .parked_chats
            .insert(key.clone(), parked);
    }

    pub(super) fn poll_parked_chats(&mut self) {
        let namespace = self.agent_session_key();
        let keys: Vec<_> = self
            .agent
            .connections
            .parked_chats
            .iter()
            .filter(|(key, chat)| {
                key.0 == namespace
                    && (!chat.pending_events.is_empty() || !chat.worktree_slots.is_empty())
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.with_parked_chat(&key, Self::drain_worktree_acp_events);
        }
    }

    /// The connected chat on show: its title and status words.
    pub(in crate::agent) fn shown_chat(&self) -> Option<(String, &'static str)> {
        self.agent.acp.client.as_ref()?;
        Some((title(&self.agent.acp), status(&self.agent.acp)))
    }

    pub(in crate::agent) fn open_chat_choices(&self) -> Vec<OpenChat> {
        let namespace = self.agent_session_key();
        let mut chats: Vec<_> = self
            .agent
            .connections
            .parked_chats
            .iter()
            .filter(|(key, _)| key.0 == namespace)
            .map(|((_, id), chat)| OpenChat {
                generation: *id,
                session_id: chat.session_id.clone(),
                title: title(chat),
                status: status(chat),
            })
            .collect();
        chats.sort_by_key(|a| a.generation);
        chats
    }
}

/// A chat's name in a list: its first message, else "New chat".
pub(super) fn title(chat: &AcpSession) -> String {
    chat.entries
        .iter()
        .find_map(|entry| match entry {
            ChatEntry::User(text) => Some(text.lines().next().unwrap_or(text).to_owned()),
            _ => None,
        })
        .unwrap_or_else(|| "New chat".into())
}

/// What a chat that is not on show is doing, in the words of its row.
pub(super) fn status(chat: &AcpSession) -> &'static str {
    if !chat.pending.is_empty() {
        return "Needs your decision";
    }
    match chat.phase {
        AcpPhase::Busy => "Running",
        AcpPhase::Compacting => "Compacting",
        AcpPhase::Cancelling => "Stopping",
        AcpPhase::NeedsAuthentication => "Sign-in required",
        AcpPhase::Authenticating => "Signing in",
        AcpPhase::Configuring => "Updating settings",
        AcpPhase::Idle => "Ready",
        _ => "Connecting",
    }
}
