//! Inputs and actions of the provider-scoped history browser.
pub(super) struct Source<'a> {
    pub(super) parked: &'a [OpenChat],
    /// Live chats of the profiles that are not on show.
    pub(super) others: &'a [crate::agent::connections::LiveChat],
    pub(super) connected: bool,
    pub(super) idle: bool,
    pub(super) parallel: bool,
    pub(super) caps: &'a tiny_core::agent::acp::AcpCapabilities,
    pub(super) rows: &'a [tiny_core::agent::acp::SessionSummary],
    pub(super) current: Option<&'a str>,
    pub(super) path: &'a std::path::Path,
    pub(super) namespace: &'a str,
    pub(super) store: Option<&'a tiny_core::config::Store>,
    /// What each listed session is doing now: running, waiting for approval, queued N.
    pub(super) badges: &'a std::collections::HashMap<String, String>,
}

pub(in crate::agent) struct OpenChat {
    pub(in crate::agent) generation: u64,
    pub(in crate::agent) session_id: Option<String>,
    pub(in crate::agent) title: String,
    pub(in crate::agent) status: &'static str,
}

impl Source<'_> {
    pub(super) fn parked_session(&self, id: &str) -> Option<&OpenChat> {
        let mut matches = self
            .parked
            .iter()
            .filter(|chat| chat.session_id.as_deref() == Some(id));
        let chat = matches.next()?;
        matches.next().is_none().then_some(chat)
    }

    pub(super) fn can_open(&self) -> bool {
        self.connected && (self.idle || self.parallel) && self.caps.can_load_session
    }

    pub(super) fn unavailable_reason(&self) -> &'static str {
        if !self.connected {
            "Connect to open saved chats"
        } else if !self.caps.can_load_session {
            "This agent cannot reopen saved chats"
        } else {
            "Wait for the current session operation to finish"
        }
    }
}

pub(super) enum Selection {
    Restore(u64),
    New,
    Fork,
    Refresh,
    Open(String),
    /// Another profile's live chat: the profile, and its parked chat if not its main one.
    Profile(String, Option<u64>),
    /// A session's new title (`id`, `title`).
    Rename(String, String),
    /// Save the open chat as a file.
    Export(super::export::Format),
}

impl Selection {
    /// Whether the choice shows a chat, so a narrow list makes way for it.
    pub(super) fn leaves_list(&self) -> bool {
        matches!(self, Self::Open(_) | Self::Restore(_) | Self::Profile(..))
    }
}
