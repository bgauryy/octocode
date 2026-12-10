//! User-initiated authentication on the same ACP connection that requested it.
use super::acp::{AcpPhase, ChatEntry, NoteKind};
use crate::app::App;
use egui::Ui;
use tiny_ui::design::toolbar;

impl App {
    /// Records the user's permission choice and sends the reply to the active `ACP` slot.
    pub(crate) fn answer_active_acp_permission(&mut self, req_id: u64, opt_id: &str) {
        let slot = self.agent.acp.clamp_active_slot();
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let Some(index) = s
            .pending
            .iter()
            .position(|request| request.request_id == req_id)
        else {
            return;
        };
        let Some(option) = s.pending[index]
            .options
            .iter()
            .find(|option| option.option_id == opt_id)
        else {
            return;
        };
        if let Some(client) = s.client.as_ref() {
            match client.answer_permission(req_id, Some(opt_id)) {
                Ok(()) => {
                    let label = option.name.clone();
                    let kind = s.pending[index].kind;
                    s.pending.remove(index);
                    let prefix = match kind {
                        tiny_core::agent::acp::PromptKind::Question => "Answered",
                        tiny_core::agent::acp::PromptKind::Permission => "Permission",
                    };
                    s.push_entry(ChatEntry::note(
                        NoteKind::Info,
                        format!("{prefix} · {label}"),
                    ));
                }
                Err(err) => self.fail(err),
            }
        }
    }

    /// Submits a free-form custom user answer to an `ask` question card.
    pub(crate) fn answer_active_acp_custom(&mut self, req_id: u64, custom_text: &str) {
        let trimmed = custom_text.trim();
        if trimmed.is_empty() {
            return;
        }
        let slot = self.agent.acp.clamp_active_slot();
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let Some(index) = s.pending.iter().position(|request| {
            request.request_id == req_id
                && request.kind == tiny_core::agent::acp::PromptKind::Question
        }) else {
            return;
        };
        if let Some(client) = s.client.as_ref() {
            match client.answer_permission_custom(req_id, trimmed) {
                Ok(()) => {
                    s.pending.remove(index);
                    s.push_entry(ChatEntry::note(
                        NoteKind::Info,
                        format!("Answered · {trimmed}"),
                    ));
                }
                Err(err) => self.fail(err),
            }
        }
    }

    pub(super) fn require_agent_auth(&mut self, slot: usize, message: String) {
        if let Some(mut s) = self.agent.acp.slot_mut(slot) {
            // Queued messages stay visible and go once sign-in opens the session.
            *s.phase = AcpPhase::NeedsAuthentication;
            s.push_entry(ChatEntry::note(NoteKind::Info, message));
        }
    }

    pub(super) fn on_slot_initialized(
        &mut self,
        slot: usize,
        caps: tiny_core::agent::acp::AcpCapabilities,
    ) {
        let previous = self
            .agent
            .acp
            .slot_mut(slot)
            .and_then(|s| s.session_id.clone());
        let can_list = caps.can_list_sessions;
        let fresh = slot == 0 && std::mem::take(&mut self.agent.acp.fresh_session);
        let saved = if fresh || !caps.can_load_session {
            None
        } else if previous.is_some() || slot != 0 {
            previous.clone()
        } else {
            match self
                .store
                .as_ref()
                .map(|store| store.choice(&self.agent_session_key()))
                .transpose()
            {
                Ok(saved) => saved.flatten(),
                Err(error) => {
                    if let Some(mut state) = self.agent.acp.slot_mut(slot) {
                        *state.capabilities = caps;
                        state.failed_load(&format!("Could not read the last open chat. {error}"));
                        if can_list && let Some(client) = state.client.as_ref() {
                            let _ = client.list_sessions();
                        }
                    }
                    return;
                }
            }
        };
        let res = {
            let Some(mut s) = self.agent.acp.slot_mut(slot) else {
                return;
            };
            *s.capabilities = caps;
            if previous.is_some() && s.client.is_some() {
                s.entries.clear();
                *s.omitted_entries = 0;
                if saved.is_none() {
                    // The peer can only start a fresh chat. Let the user send the draft there.
                    s.restore_queue();
                    *s.session_id = None;
                    s.push_entry(ChatEntry::note(
                        NoteKind::Info,
                        "This agent started a new chat because it cannot reopen the previous one.",
                    ));
                }
            }
            let Some(client) = s.client.as_ref() else {
                return;
            };
            if can_list {
                let _ = client.list_sessions();
            }
            if let Some(sid) = saved {
                *s.phase = AcpPhase::LoadingSaved;
                *s.session_id = Some(sid.clone());
                client.load_session(&sid)
            } else {
                client.new_session()
            }
        };
        if let Err(err) = res {
            self.on_slot_error(slot, &err.to_string());
        }
    }

    pub(super) fn resume_after_auth(&mut self, slot: usize) {
        if let Some(s) = self.agent.acp.slot_mut(slot)
            && let Some(client) = s.client
        {
            s.entries.clear();
            *s.omitted_entries = 0;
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
            let sign_in = toolbar::control(
                ui,
                "Sign in",
                "Provider sign-in options",
                false,
                f32::INFINITY,
            );
            let mut error = None;
            egui::Popup::menu(&sign_in).show(|ui| {
                if state.capabilities.auth_methods.is_empty() {
                    ui.label("Sign in using the provider CLI.");
                }
                for (id, name) in &state.capabilities.auth_methods {
                    if ui
                        .add_enabled(!self.restricted, egui::Button::new(name))
                        .clicked()
                        && let Some(client) = state.client.as_ref()
                    {
                        match client.authenticate(id) {
                            Ok(()) => *state.phase = AcpPhase::Authenticating,
                            Err(err) => error = Some(err),
                        }
                        ui.close();
                        break;
                    }
                }
            });
            if let Some(err) = error {
                self.fail(err);
            }
            return true;
        }
        if *state.phase == AcpPhase::Authenticating {
            let waiting = toolbar::control(
                ui,
                "Signing in…",
                "Waiting for provider sign-in",
                false,
                f32::INFINITY,
            );
            let disconnect = egui::Popup::menu(&waiting)
                .show(|ui| slot == 0 && ui.button("Disconnect").clicked());
            if disconnect.is_some_and(|response| response.inner) {
                state.client.take();
                *state.phase = AcpPhase::Idle;
                self.agent.acp.connection_id = self.agent.connections.next_generation();
            }
            return true;
        }
        false
    }
}
