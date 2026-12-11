//! The live chats of profiles that are not on show, and the way back to one of them.
use super::{chats, history_key, profile_key};
use crate::agent::AgentTab;
use crate::agent::acp::AcpSession;
use crate::app::App;

/// A connected chat of another profile, as Chat history lists it.
pub(in crate::agent) struct LiveChat {
    pub(in crate::agent) profile: String,
    /// The profile's provider icon and name.
    pub(in crate::agent) label: String,
    /// `None` for the profile's main chat, else the parked chat's connection.
    pub(in crate::agent) generation: Option<u64>,
    pub(in crate::agent) title: String,
    pub(in crate::agent) status: &'static str,
}

impl LiveChat {
    /// The name a scripted click finds the row by.
    pub(in crate::agent) fn target(&self) -> String {
        match self.generation {
            Some(generation) => format!("profile-chat:{}:{generation}", self.profile),
            None => format!("profile-chat:{}", self.profile),
        }
    }
}

impl App {
    /// Every connected chat of a profile other than the one on show, in profile order.
    pub(in crate::agent) fn other_profile_chats(&self) -> Vec<LiveChat> {
        if self.in_split_dock() || self.restricted {
            return Vec::new();
        }
        let current = self.current_profile_name();
        let mut found = Vec::new();
        for (name, profile) in &self.config.agent.profiles {
            if current == Some(name.as_str()) {
                continue;
            }
            let Some(key) = profile_key(&self.config, Some(name)) else {
                continue;
            };
            let label = crate::agent::provider_icons::profile_label(name, Some(profile));
            let row = |generation, chat: &AcpSession| LiveChat {
                profile: name.clone(),
                label: label.clone().into_owned(),
                generation,
                title: chats::title(chat),
                status: chats::status(chat),
            };
            if let Some((main, _)) = self.agent.connections.inactive.get(&key)
                && chats::listed(main)
            {
                found.push(row(None, main));
            }
            let namespace = history_key(Some(&key), &self.root);
            let mut parked: Vec<_> = self
                .agent
                .connections
                .parked_chats
                .iter()
                .filter(|((space, _), chat)| *space == namespace && chats::listed(chat))
                .map(|((_, generation), chat)| (*generation, chat))
                .collect();
            parked.sort_by_key(|(generation, _)| *generation);
            found.extend(parked.into_iter().map(|(g, chat)| row(Some(g), chat)));
        }
        found
    }

    /// Shows `profile` and, when `generation` names one of its parked chats, that chat. The
    /// chats keep their connections and conversations: nothing is started or carried over. `false`, with a notice, when that
    /// profile or chat is not on show afterwards.
    pub(in crate::agent) fn open_profile_chat(
        &mut self,
        profile: &str,
        generation: Option<u64>,
    ) -> bool {
        if !self.config.agent.profiles.contains_key(profile) {
            self.notify("This agent profile no longer exists.", false);
            return false;
        }
        if self.in_split_dock() {
            self.notify("Leave the split view to switch agents.", false);
            return false;
        }
        let before = self.agent.connections.selection.clone();
        self.show_agent_profile(profile.to_owned());
        if self.agent.connections.active != profile_key(&self.config, Some(profile)) {
            // The switch waits on a dock draw or a background profile: nothing changed hands,
            // so no later sync may switch behind the person's back either.
            self.agent.connections.selection = before;
            self.notify(
                "Wait for the other agent to finish its update, then switch.",
                false,
            );
            return false;
        }
        self.agent.tab = AgentTab::Chat;
        let Some(generation) = generation else {
            return true;
        };
        self.restore_parallel_chat(generation);
        self.agent.acp.connection_id == generation
    }
}
