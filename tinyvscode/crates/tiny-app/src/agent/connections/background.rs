//! A profile the user switched away from keeps working: its streamed text, approvals,
//! finished turns and queued prompts are applied while another profile is on show. The same
//! holds for a docked chat that is no longer beside the editor.
use super::split::DockBinding;
use super::{history_key, profile_key};
use crate::agent::acp::AcpSession;
use crate::app::App;

/// Whose session is applying its events while another one is on show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Background {
    /// A configured profile's.
    Profile,
    /// The configured agent's, started while no profile was chosen.
    Unbound,
}

/// The name the configured agent goes by where profiles are listed.
const UNBOUND: &str = "Default agent";

impl App {
    /// Applies what arrived for every profile session that is not on show.
    pub(super) fn poll_inactive_profiles(&mut self) {
        let keys: Vec<String> = self
            .agent
            .connections
            .inactive
            .iter()
            .filter(|(key, (session, _))| self.needs_poll(key, session, ""))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            self.with_inactive_profile(&key, |app| {
                app.drain_worktree_acp_events();
                app.poll_parked_chats();
            });
        }
    }

    /// Applies what arrived for every docked chat other than the one beside the editor.
    pub(super) fn poll_docked_profiles(&mut self) {
        let shown = self.agent.connections.dock.as_ref().map(|dock| &dock.key);
        let keys: Vec<String> = self
            .agent
            .connections
            .docked
            .iter()
            .filter(|(key, session)| Some(*key) != shown && self.needs_poll(key, session, ":dock"))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            let Some(name) = self.profile_named_by(&key) else {
                continue;
            };
            let dock = DockBinding { name, key };
            let outer = self
                .agent
                .connections
                .background
                .replace(Background::Profile);
            self.with_docked(&dock, |app| {
                app.drain_worktree_acp_events();
                app.poll_parked_chats();
            });
            self.agent.connections.background = outer;
        }
    }

    /// What the profile's session is doing while another profile is on show.
    pub(crate) fn profile_status(&self, name: &str) -> Option<&'static str> {
        if self.current_profile_name() == Some(name) {
            return None;
        }
        let key = profile_key(&self.config, Some(name))?;
        let (session, _) = self.agent.connections.inactive.get(&key)?;
        session.client.as_ref()?;
        Some(super::chats::status(session))
    }

    /// The profile of the chat applying its events off show, if one is.
    pub(crate) fn background_profile(&self) -> Option<&str> {
        match self.agent.connections.background? {
            Background::Profile => self.current_profile_name(),
            Background::Unbound => Some(UNBOUND),
        }
    }

    /// Whether the session bound to `key`, or a chat parked beside it, has work waiting.
    fn needs_poll(&self, key: &str, session: &AcpSession, suffix: &str) -> bool {
        let namespace = history_key(Some(key), &self.root) + suffix;
        busy(session)
            || self
                .agent
                .connections
                .parked_chats
                .iter()
                .any(|((name, _), chat)| *name == namespace && busy(chat))
    }

    /// Runs `work` with the parked session of profile `key` in place of the one on show.
    fn with_inactive_profile(&mut self, key: &str, work: impl FnOnce(&mut Self)) {
        let (selection, kind) = match self.profile_named_by(key) {
            Some(name) => (Some(name), Background::Profile),
            None if profile_key(&self.config, None).as_deref() == Some(key) => {
                (None, Background::Unbound)
            }
            None => return,
        };
        let Some((session, terminal)) = self.agent.connections.inactive.remove(key) else {
            return;
        };
        let connections = &mut self.agent.connections;
        let shown_key = connections.active.replace(key.to_owned());
        let shown_selection = std::mem::replace(&mut connections.selection, selection);
        let outer = connections.background.replace(kind);
        let shown = std::mem::replace(&mut self.agent.acp, session);
        let shown_terminal = std::mem::replace(&mut self.agent.terminal_id, terminal);
        work(self);
        let session = std::mem::replace(&mut self.agent.acp, shown);
        let terminal = std::mem::replace(&mut self.agent.terminal_id, shown_terminal);
        let connections = &mut self.agent.connections;
        connections.background = outer;
        connections.selection = shown_selection;
        connections.active = shown_key;
        connections
            .inactive
            .insert(key.to_owned(), (session, terminal));
    }

    /// The profile whose session is bound to `key`.
    pub(super) fn profile_named_by(&self, key: &str) -> Option<String> {
        self.config
            .agent
            .profiles
            .keys()
            .find(|id| profile_key(&self.config, Some(id)).as_deref() == Some(key))
            .cloned()
    }
}

fn busy(session: &AcpSession) -> bool {
    !session.pending_events.is_empty() || !session.worktree_slots.is_empty()
}
