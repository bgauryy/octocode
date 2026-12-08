//! User-initiated authentication on the same ACP connection that requested it.
use super::acp::{AcpPhase, ChatEntry};
use crate::app::App;
use egui::{Button, Ui};

impl App {
    pub(super) fn require_agent_auth(&mut self, slot: usize, message: String) {
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            *s.phase = AcpPhase::NeedsAuthentication;
            if let Some(submitted) = s.submitted.take() {
                if s.draft.is_empty() {
                    *s.draft = submitted;
                } else {
                    s.push_entry(ChatEntry::Note(format!("Unsent prompt: {submitted}")));
                }
            }
            s.push_entry(ChatEntry::Note(message));
        }
    }

    pub(super) fn resume_after_auth(&mut self, slot: usize) {
        if let Some(s) = self.agent.acp.slot_mut(slot)
            && let Some(client) = s.client
        {
            let result = if let Some(id) = s.session_id {
                *s.phase = AcpPhase::LoadingSaved;
                client.load_session(id)
            } else {
                *s.phase = AcpPhase::Starting;
                client.new_session()
            };
            if let Err(err) = result {
                self.on_slot_error(slot, &err.to_string());
            }
        }
    }

    pub(super) fn authentication_controls(&mut self, ui: &mut Ui, slot: usize) -> bool {
        let Some(state) = self.agent.acp.slot_mut(slot) else {
            return false;
        };
        if *state.phase == AcpPhase::NeedsAuthentication {
            if state.capabilities.auth_methods.is_empty() {
                ui.label("Sign in using the provider CLI.");
            }
            for (id, name) in &state.capabilities.auth_methods {
                let button =
                    ui.add_enabled(!self.restricted, Button::new(format!("Sign in · {name}")));
                if button.clicked()
                    && let Some(client) = state.client.as_ref()
                {
                    match client.authenticate(id) {
                        Ok(()) => *state.phase = AcpPhase::Authenticating,
                        Err(err) => {
                            self.fail(err);
                            return true;
                        }
                    }
                    break;
                }
            }
            return true;
        }
        if *state.phase == AcpPhase::Authenticating {
            ui.label("Waiting for sign-in…");
            if slot == 0 && ui.button("Disconnect").clicked() {
                state.client.take();
                *state.phase = AcpPhase::Idle;
                self.agent.acp.connection_id = self.agent.connections.next_generation();
            }
            return true;
        }
        false
    }
}
