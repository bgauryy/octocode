//! Navigation operations shared by the chat toolbar and history.
use crate::agent::acp::AcpPhase;
use crate::app::App;

impl App {
    /// Starts a fresh `ACP` session on the active slot (`New Session` in the panel header).
    pub(crate) fn start_new_acp_session(&mut self) {
        if self.navigate_parallel_chat(None) {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|mut s| {
            if *s.phase != AcpPhase::Idle {
                return None;
            }
            s.switch_draft(None);
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.omitted_entries = 0;
            *s.models = None;
            *s.cache_policies = None;
            *s.session_id = None;
            *s.phase = AcpPhase::Starting;
            Some(client.new_session())
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Forks the active idle `ACP` session into a new durable `sessionId` sharing its warm prefix.
    pub(crate) fn fork_active_acp_session(&mut self) {
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|s| {
            if *s.phase != AcpPhase::Idle || !s.capabilities.can_compact_session {
                return None;
            }
            let sid = s.session_id.clone()?;
            let client = s.client.as_ref()?;
            *s.phase = AcpPhase::Configuring;
            Some(client.fork_session(&sid))
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Switches to a previously saved `ACP` session on the active slot (`session/load`).
    pub(crate) fn switch_acp_session(&mut self, session_id: &str) {
        if self.navigate_parallel_chat(Some(session_id)) {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|mut s| {
            if *s.phase != AcpPhase::Idle {
                return None;
            }
            s.switch_draft(Some(session_id));
            let client = s.client.as_ref()?;
            s.entries.clear();
            *s.omitted_entries = 0;
            *s.models = None;
            *s.cache_policies = None;
            *s.session_id = Some(session_id.to_owned());
            *s.phase = AcpPhase::LoadingSaved;
            Some(client.load_session(session_id))
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }
}
