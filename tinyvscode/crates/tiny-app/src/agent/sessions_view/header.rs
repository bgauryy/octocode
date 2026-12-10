//! The chat header's actions, for any view that draws the header: new chat, connect, the
//! session list, a worktree agent and the session model.
use super::AcpPhase;
use crate::app::{Action, App};

impl App {
    /// Whether **New Chat** can start one now: connected, and idle (or chats run side by side).
    pub(crate) fn new_chat_enabled(&mut self) -> bool {
        let parallel = self.parallel_chat_navigation();
        let slot = self.agent.acp.clamp_active_slot();
        self.agent
            .acp
            .slot_mut(slot)
            .is_some_and(|s| s.client.is_some() && (*s.phase == AcpPhase::Idle || parallel))
    }

    /// Whether chat slot `slot` has an agent connected.
    pub(crate) fn chat_connected(&mut self, slot: usize) -> bool {
        self.agent
            .acp
            .slot_mut(slot)
            .is_some_and(|s| s.client.is_some())
    }

    /// **Connect**: a worktree chat reconnects in its worktree; the root chat connects in place
    /// in a split dock and opens the agent otherwise.
    pub(crate) fn connect_chat(&mut self, slot: usize) {
        if self.restricted {
            return;
        }
        if slot > 0 {
            if let Err(err) = self.reconnect_worktree_chat(slot) {
                self.fail(err);
            }
        } else if self.in_split_dock() {
            self.connect_chat_in_place();
        } else {
            self.actions.push(Action::OpenAgent);
        }
    }

    /// Whether the session list is open in a chat `width` wide.
    pub(crate) fn sessions_open(&self, width: f32) -> bool {
        self.agent.acp.browser.is_open(width)
    }

    /// Shows or hides the session list of a chat `width` wide.
    pub(crate) fn toggle_sessions(&mut self, width: f32) {
        let open = self.agent.acp.browser.is_open(width);
        self.agent.acp.browser.open = Some(!open);
    }

    /// Whether another agent can start in an isolated worktree
    /// ([`App::spawn_worktree_acp_slot`]).
    pub(crate) fn can_new_worktree_chat(&self) -> bool {
        !self.restricted
            && self.agent.acp.worktree_slots.len() < tiny_core::git::MAX_SANDBOXES_PER_REPO
    }

    /// Starts an agent in a new isolated worktree, or says why it cannot.
    pub(crate) fn new_worktree_chat(&mut self) {
        if let Err(err) = self.spawn_worktree_acp_slot() {
            self.fail(err);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::app::App;

    #[test]
    fn the_header_actions_follow_the_chat_state() {
        let (home, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        assert!(
            !app.new_chat_enabled() && !app.chat_connected(0),
            "no agent yet"
        );
        assert!(app.can_new_worktree_chat());
        let open = app.sessions_open(800.0);
        app.toggle_sessions(800.0);
        assert_eq!(app.sessions_open(800.0), !open);
        app.restricted = true;
        assert!(!app.can_new_worktree_chat());
        app.connect_chat(0);
        assert!(app.actions.is_empty(), "a restricted folder starts nothing");
    }
}
