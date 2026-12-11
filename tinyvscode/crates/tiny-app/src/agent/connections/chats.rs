//! Independent root chats retain their live transports when another chat is selected.
use super::{history_key, profile_key};
use crate::agent::acp::{AcpPhase, AcpSession, ChatEntry};
use crate::agent::chat_tabs::{ChatTab, Place, neighbour, tab_order};
use crate::agent::provider_icons::{profile_icon, profile_label};
use crate::agent::sessions_view::OpenChat;
use crate::app::App;
use tiny_core::config::AgentKind;

/// Where a chat that is not on show and owns a session ID lives.
enum LiveMatch {
    /// A parked chat of the profile on show.
    Parked((String, u64)),
    /// A chat of another profile: its main chat (`None`) or a parked one.
    Profile(String, Option<u64>),
    /// The chat drawn in the split dock.
    Docked,
}

impl App {
    pub(in crate::agent) fn parallel_chat_navigation(&self) -> bool {
        self.agent.acp.active_slot == 0
            && !self.restricted
            && self.agent.acp.session_id.is_some()
            && matches!(self.agent.acp.phase, AcpPhase::Idle | AcpPhase::Busy)
    }

    /// Whether the chat on show may leave the screen: a connected chat only between handshakes.
    fn shown_chat_movable(&self) -> bool {
        self.agent.acp.active_slot == 0
            && !self.restricted
            && (self.agent.acp.client.is_none()
                || matches!(self.agent.acp.phase, AcpPhase::Idle | AcpPhase::Busy))
    }

    fn refuse_chat_switch(&mut self) {
        let text = if self.agent.acp.active_slot != 0 || self.restricted {
            "Return to the main chat to switch chats."
        } else {
            "Wait for the current chat to finish connecting, then switch."
        };
        self.notify(text, false);
    }

    /// The parked place the chat on show would take; `None` when it is dropped instead (see [`kept`]).
    fn park_key(&self, namespace: &str) -> Option<(String, u64)> {
        kept(&self.agent.acp).then(|| (namespace.to_owned(), self.agent.acp.connection_id))
    }

    /// Parks `chat` under `key`; a chat that no list would show is dropped.
    fn park(&mut self, key: Option<(String, u64)>, chat: AcpSession) -> Option<AcpSession> {
        match key {
            Some(key) => {
                self.agent.connections.parked_chats.insert(key, chat);
                None
            }
            None => Some(chat),
        }
    }

    /// The one live chat that owns `session_id`, in any profile; `None` when there is none
    /// or more than one.
    fn live_chat_with_session(&self, session_id: &str) -> Option<LiveMatch> {
        let namespace = self.agent_session_key();
        let owns = |chat: &AcpSession| kept(chat) && chat.session_id.as_deref() == Some(session_id);
        let profile_where = |matches: &dyn Fn(&str) -> bool| {
            self.config
                .agent
                .profiles
                .keys()
                .find(|name| matches(name))
                .cloned()
        };
        let mut found = Vec::new();
        for ((space, generation), chat) in &self.agent.connections.parked_chats {
            if !owns(chat) {
                continue;
            }
            found.push(if *space == namespace {
                Some(LiveMatch::Parked((space.clone(), *generation)))
            } else {
                profile_where(&|name| {
                    history_key(profile_key(&self.config, Some(name)).as_deref(), &self.root)
                        == *space
                })
                .map(|name| LiveMatch::Profile(name, Some(*generation)))
            });
        }
        for (key, (chat, _)) in &self.agent.connections.inactive {
            if owns(chat) {
                found.push(
                    profile_where(&|name| {
                        profile_key(&self.config, Some(name)).as_deref() == Some(key.as_str())
                    })
                    .map(|name| LiveMatch::Profile(name, None)),
                );
            }
        }
        if self.agent.connections.docked.values().any(owns) {
            found.push(Some(LiveMatch::Docked));
        }
        if found.len() == 1 {
            found.pop().flatten()
        } else {
            None
        }
    }

    pub(in crate::agent) fn navigate_parallel_chat(&mut self, target: Option<&str>) -> bool {
        if !self.parallel_chat_navigation() {
            return false;
        }
        if target == self.agent.acp.session_id.as_deref() {
            return true;
        }
        let namespace = self.agent_session_key();
        let mut wanted = None;
        match target.and_then(|id| self.live_chat_with_session(id)) {
            Some(LiveMatch::Parked(key)) => wanted = Some(key),
            Some(LiveMatch::Profile(profile, generation)) => {
                // The chat keeps its own connection; a second one is never started for it.
                self.open_profile_chat(&profile, generation);
                return true;
            }
            Some(LiveMatch::Docked) => {
                self.notify("This chat is open in the split view.", false);
                return true;
            }
            None => {}
        }
        let previous_key = self.park_key(&namespace);
        if previous_key
            .as_ref()
            .is_some_and(|key| self.agent.connections.parked_chats.contains_key(key))
            && previous_key != wanted
        {
            self.notify(
                "Another open chat holds this chat's place; close it, then switch.",
                false,
            );
            return true;
        }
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
        let dropped = self.park(previous_key.clone(), previous);
        if let Some(launch) = launch {
            self.ensure_acp_started(launch);
            if self.agent.acp.client.is_none() {
                // Failed spawn must not strand the running conversation or its decisions.
                let previous = previous_key
                    .and_then(|key| self.agent.connections.parked_chats.remove(&key))
                    .or(dropped);
                if let Some(previous) = previous {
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

    /// Shows the parked chat `generation` of the profile on show. A refusal leaves the chat
    /// on show in place and says why; success shows a chat whose `connection_id` is
    /// `generation`.
    pub(in crate::agent) fn restore_parallel_chat(&mut self, generation: u64) {
        if !self.shown_chat_movable() {
            self.refuse_chat_switch();
            return;
        }
        let namespace = self.agent_session_key();
        let key = (namespace.clone(), generation);
        let Some(mut next) = self.agent.connections.parked_chats.remove(&key) else {
            self.notify("This chat is no longer open.", false);
            return;
        };
        let previous_key = self.park_key(&namespace);
        if previous_key
            .as_ref()
            .is_some_and(|key| self.agent.connections.parked_chats.contains_key(key))
        {
            self.agent.connections.parked_chats.insert(key, next);
            self.notify(
                "Another open chat holds this chat's place; close it, then switch.",
                false,
            );
            return;
        }
        next.browser.follow_navigation(&self.agent.acp.browser);
        let previous = std::mem::replace(&mut self.agent.acp, next);
        // A chat with no connection, transcript or session is dropped, not parked.
        let _dropped = self.park(previous_key, previous);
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
            .filter(|(key, chat)| key.0 == namespace && listed(chat))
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

    /// The open chats of every profile, for the tab row: none in a worktree slot, a
    /// restricted workspace or the split dock, where chats do not switch.
    pub(in crate::agent) fn chat_tabs(&self) -> Vec<ChatTab> {
        if self.agent.acp.active_slot != 0 || self.restricted || self.in_split_dock() {
            return Vec::new();
        }
        let profiles = &self.config.agent.profiles;
        let face = |name: Option<&str>| {
            let profile = name.and_then(|name| profiles.get(name));
            let agent = name.map_or_else(
                || "Agent".to_owned(),
                |name| profile_label(name, profile).into_owned(),
            );
            (agent, profile.and_then(profile_icon))
        };
        let tab = |generation, chat: &AcpSession, place, (agent, icon), shown| ChatTab {
            generation,
            place,
            session_id: chat.session_id.clone(),
            agent,
            icon,
            title: title(chat),
            status: status(chat),
            shown,
            working: working(chat),
        };
        let here = face(self.current_profile_name());
        let shown = listed(&self.agent.acp).then(|| {
            let chat = &self.agent.acp;
            tab(chat.connection_id, chat, Place::Here, here.clone(), true)
        });
        let namespace = self.agent_session_key();
        let mut others = Vec::new();
        for ((space, generation), chat) in &self.agent.connections.parked_chats {
            if !listed(chat) {
                continue;
            }
            if *space == namespace {
                others.push(tab(*generation, chat, Place::Here, here.clone(), false));
            } else if let Some(name) = self.profile_of_namespace(space) {
                let place = Place::Parked(name.clone());
                others.push(tab(*generation, chat, place, face(Some(&name)), false));
            }
        }
        for (key, (chat, _)) in &self.agent.connections.inactive {
            if let Some(name) = self.profile_of_key(key).filter(|_| listed(chat)) {
                let place = Place::Main(name.clone());
                others.push(tab(
                    chat.connection_id,
                    chat,
                    place,
                    face(Some(&name)),
                    false,
                ));
            }
        }
        tab_order(shown, others)
    }

    /// The profile whose chats are stored under `namespace` in this folder.
    fn profile_of_namespace(&self, namespace: &str) -> Option<String> {
        self.config
            .agent
            .profiles
            .keys()
            .find(|name| {
                history_key(profile_key(&self.config, Some(name)).as_deref(), &self.root)
                    == namespace
            })
            .cloned()
    }

    /// The profile whose connection is bound under `key`.
    fn profile_of_key(&self, key: &str) -> Option<String> {
        self.config
            .agent
            .profiles
            .keys()
            .find(|name| profile_key(&self.config, Some(name)).as_deref() == Some(key))
            .cloned()
    }

    /// Brings `tab` on screen, switching profile when it belongs to another. `true` when
    /// it is on show afterwards; a refusal has said why.
    pub(in crate::agent) fn show_chat_tab(&mut self, tab: &ChatTab) -> bool {
        match &tab.place {
            Place::Here => {
                self.restore_parallel_chat(tab.generation);
                self.agent.acp.connection_id == tab.generation
            }
            Place::Main(profile) => {
                if !self.shown_chat_movable() {
                    self.refuse_chat_switch();
                    return false;
                }
                self.open_profile_chat(profile, None)
            }
            Place::Parked(profile) => {
                if !self.shown_chat_movable() {
                    self.refuse_chat_switch();
                    return false;
                }
                self.open_profile_chat(profile, Some(tab.generation))
            }
        }
    }

    /// The agents a new chat can start on, the one on show first: name, label and whether
    /// it can start now. The agent on show starts one only between replies when chats
    /// cannot run side by side.
    pub(in crate::agent) fn new_chat_agents(&mut self) -> Vec<(String, String, bool)> {
        let here = self.current_profile_name().map(str::to_owned);
        let here_ready = self.new_chat_enabled() || self.agent.acp.client.is_none();
        let mut agents: Vec<_> = self
            .config
            .agent
            .profiles
            .iter()
            .filter(|(_, profile)| profile.kind != AgentKind::Terminal)
            .map(|(name, profile)| {
                let label = profile_label(name, Some(profile)).into_owned();
                let mine = here.as_deref() == Some(name.as_str());
                (name.clone(), label, !mine || here_ready)
            })
            .collect();
        agents.sort_by_key(|(name, _, _)| here.as_deref() != Some(name.as_str()));
        agents
    }

    /// A new chat on `profile`, beside the open ones, which keep running. The agent on show
    /// starts another chat; another agent is brought up and starts a fresh chat rather than
    /// resuming the last one.
    pub(in crate::agent) fn new_agent_session(&mut self, profile: &str) {
        let same = self.current_profile_name() == Some(profile);
        if !same && !self.open_profile_chat(profile, None) {
            return;
        }
        self.show_tiny_agent();
        if self.agent.acp.client.is_none() {
            if self.structured_profile_selected() {
                if !listed(&self.agent.acp) {
                    self.agent.acp.session_id = None;
                }
                self.agent.acp.fresh_session = !listed(&self.agent.acp);
                self.open_agent();
            }
        } else if (same || listed(&self.agent.acp)) && self.new_chat_enabled() {
            self.start_new_acp_session();
        }
    }

    /// Closes the open chat `generation`, of any profile, and ends its connection. The chat
    /// on show first hands the screen to its neighbour tab. A chat that is replying, waits
    /// on a decision or runs worktree agents stays open and says why.
    pub(in crate::agent) fn close_chat_tab(&mut self, generation: u64) {
        if generation == self.agent.acp.connection_id && listed(&self.agent.acp) {
            if !closable(&self.agent.acp) {
                self.notify(CLOSE_REFUSED, false);
                return;
            }
            let tabs = self.chat_tabs();
            let Some(next) = neighbour(&tabs, generation) else {
                self.notify("This is the only open chat.", false);
                return;
            };
            if !self.show_chat_tab(&next.clone()) {
                return;
            }
        }
        let connections = &mut self.agent.connections;
        if let Some(key) = connections
            .parked_chats
            .iter()
            .find(|(_, chat)| chat.connection_id == generation)
            .map(|(key, _)| key.clone())
        {
            if closable(&connections.parked_chats[&key]) {
                connections.parked_chats.remove(&key);
            } else {
                self.notify(CLOSE_REFUSED, false);
            }
            return;
        }
        let Some(key) = connections
            .inactive
            .iter()
            .find(|(_, (chat, _))| chat.connection_id == generation)
            .map(|(key, _)| key.clone())
        else {
            self.notify("This chat is no longer open.", false);
            return;
        };
        if closable(&connections.inactive[&key].0) {
            connections.inactive.remove(&key);
        } else {
            self.notify(CLOSE_REFUSED, false);
        }
    }
}

#[cfg(any(test, feature = "scripted"))]
impl App {
    /// Parks a demo chat in the profile on show: one message, in `phase`.
    pub(in crate::agent) fn park_demo_chat(&mut self, said: &str, phase: AcpPhase) {
        let generation = self.agent.connections.next_generation();
        let mut chat = AcpSession::default();
        chat.connection_id = generation;
        chat.session_id = Some(format!("demo-{generation}"));
        chat.phase = phase;
        chat.entries.push(ChatEntry::User(said.into()));
        let key = (self.agent_session_key(), generation);
        self.agent.connections.parked_chats.insert(key, chat);
    }
}

const CLOSE_REFUSED: &str = "Stop this chat's reply or answer its question before closing it.";

/// Whether a chat is replying or waits on a decision.
fn working(chat: &AcpSession) -> bool {
    !chat.pending.is_empty()
        || matches!(
            chat.phase,
            AcpPhase::Busy | AcpPhase::Compacting | AcpPhase::Cancelling | AcpPhase::Configuring
        )
}

/// Whether closing a chat loses nothing in flight: no reply, no decision, no worktree agent.
fn closable(chat: &AcpSession) -> bool {
    !working(chat) && chat.worktree_slots.is_empty()
}

/// Whether a chat that is not on show belongs in a list: it holds a connection or a
/// transcript. The one rule for listing parked and inactive chats.
pub(super) fn listed(chat: &AcpSession) -> bool {
    chat.client.is_some() || !chat.entries.is_empty()
}

/// Whether a chat that leaves the screen is parked rather than dropped: a listed chat, or
/// one bound to a session, which a click on that session shows again without reloading.
fn kept(chat: &AcpSession) -> bool {
    listed(chat) || chat.session_id.is_some()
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
