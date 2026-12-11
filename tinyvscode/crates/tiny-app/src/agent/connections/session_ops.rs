//! Navigation operations shared by the chat toolbar and history.
use crate::agent::acp::AcpPhase;
use crate::app::App;

impl App {
    /// Starts a fresh `ACP` session on the active slot (`New Session` in the panel header).
    pub(crate) fn start_new_acp_session(&mut self) {
        self.open_acp_session(None);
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
            let result = client.fork_session(&sid);
            if result.is_ok() {
                *s.phase = AcpPhase::Configuring;
            }
            Some(result)
        });
        if let Some(Err(err)) = res {
            self.fail(err);
        }
    }

    /// Switches to a previously saved `ACP` session on the active slot (`session/load`).
    pub(crate) fn switch_acp_session(&mut self, session_id: &str) {
        self.open_acp_session(Some(session_id));
    }

    fn open_acp_session(&mut self, target: Option<&str>) {
        if self.navigate_parallel_chat(target) {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        let res = self.agent.acp.slot_mut(slot).and_then(|mut s| {
            if *s.phase != AcpPhase::Idle {
                return None;
            }
            let Some(client) = s.client.as_ref() else {
                return Some(Err(anyhow::anyhow!(
                    "Connect the agent first, then open the chat."
                )));
            };
            let request = match target {
                Some(id) => client.load_session(id),
                None => client.new_session(),
            };
            if let Err(error) = request {
                return Some(Err(error));
            }
            s.switch_draft(target);
            s.entries.clear();
            *s.omitted_entries = 0;
            *s.models = None;
            *s.cache_policies = None;
            *s.session_id = target.map(str::to_owned);
            *s.phase = if target.is_some() {
                AcpPhase::LoadingSaved
            } else {
                AcpPhase::Starting
            };
            Some(Ok(()))
        });
        match res {
            Some(Ok(())) => {}
            Some(Err(err)) => self.fail(err),
            // A click during a handshake is refused visibly, never dropped.
            None => self.notify(
                "Wait for the current chat to finish connecting, then switch.",
                false,
            ),
        }
    }
}
