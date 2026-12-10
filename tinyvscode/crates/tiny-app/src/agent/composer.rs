//! A compact chat footer. Long drafts scroll independently from its actions and transcript.
use eframe::egui::{self, Stroke, TextEdit, Ui};
use tiny_core::config::AgentKind;

use super::acp::AcpPhase;
use super::acp::queue::MAX_QUEUED;
use crate::app::App;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme};
mod actions;
mod file_picker;
mod keys;
mod picker;
pub(super) mod queue_rows;
mod skill_picker;

const INNER_Y: i8 = 6;
const LINE: f32 = design::HAIRLINE;

pub(super) fn height(ui: &Ui, has_draft: bool, chat: egui::Id) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let line_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let single = line_height.max(ui.spacing().interact_size.y);
    let measured = if has_draft {
        ui.data(|d| d.get_temp::<f32>(chat.with("draft-height")))
    } else {
        None
    };
    measured
        .unwrap_or(single)
        .clamp(single, (4.0 * line_height).max(single))
        .ceil()
        + design::UNIT
        + design::BUTTON
        + 2.0 * (f32::from(INNER_Y) + LINE)
}

impl App {
    fn direct_chat_profile(&self) -> Option<(String, String)> {
        let id = self.current_profile_name()?;
        let profile = self.config.agent.profiles.get(id)?;
        if profile.kind != AgentKind::Api {
            return None;
        }
        let model = profile
            .default_model
            .as_ref()
            .or_else(|| profile.models.first());
        Some((
            id.to_owned(),
            model.map_or_else(|| id.to_owned(), |m| format!("{id} · {m}")),
        ))
    }

    fn chat_slot_root(&self, slot: usize) -> &std::path::Path {
        slot.checked_sub(1)
            .and_then(|index| self.agent.acp.worktree_slots.get(index))
            .map_or(self.root.as_path(), |state| {
                state.sandbox.worktree_path.as_path()
            })
    }

    fn model_menu<'a>(
        (models, cache): (
            Option<&'a tiny_core::agent::acp::ModelOptions>,
            Option<&'a tiny_core::agent::acp::ModeOptions>,
        ),
        profile: Option<&'a (String, String)>,
        workspace: &'a std::path::Path,
        offline: bool,
        open_on_arrival: bool,
    ) -> Option<super::session_model::Menu<'a>> {
        let (id, caption) = profile?;
        Some(super::session_model::Menu {
            model: models,
            cache,
            offline,
            caption: Some(caption.as_str()),
            workspace: Some((workspace, id.as_str())),
            open_on_arrival,
        })
    }

    /// The footer of a chat. A message is accepted in every phase: it goes now when the agent
    /// is idle and waits in the queue above the field otherwise.
    pub(super) fn draw_acp_composer(&mut self, ui: &mut Ui, chat: egui::Id) {
        let compact_context = self.draw_editor_context(ui);
        let slot = self.agent.acp.clamp_active_slot();
        let profile = self.direct_chat_profile();
        let direct = profile.is_some();
        let trusted = !self.restricted && !self.workspace_spec.is_empty();
        let connection = self.agent.acp.connection_id;
        let focus = std::mem::take(&mut self.agent.acp.focus_input);
        let workspace = self.chat_slot_root(slot).to_owned();
        let open_model_menu = self.take_model_menu_request(slot);
        let state = self.agent.acp.slot_mut(slot).expect("clamped slot");
        let model_menu = Self::model_menu(
            (state.models.as_ref(), state.cache_policies.as_ref()),
            profile.as_ref(),
            &workspace,
            slot == 0 && state.client.is_none(),
            open_model_menu,
        );
        let (draft, phase) = (state.draft, *state.phase);
        let queued = queue_rows::show(ui, &self.theme, state.queue, phase);
        let queue_full = state.queue.len() >= MAX_QUEUED;
        let frame = ui.ctx().cumulative_frame_nr();
        let visible_thought =
            ui.data(|d| d.get_temp::<u64>(chat.with("visible-thinking")) == Some(frame));
        let awaiting_prompt = state.pending.first().map(|p| p.kind);
        let activity =
            super::activity_label::current(phase, awaiting_prompt, state.entries, visible_thought);
        let input_id = ui.make_persistent_id(("chat-draft", connection, slot));
        let focused = ui.memory(|memory| memory.has_focus(input_id));
        let slash = skill_picker::Slash {
            direct,
            sessions: state.capabilities.can_compact_session,
            workspace: &workspace,
            personal: &self.home,
        };
        let lists = trusted.then_some((&slash, self.files.as_slice()));
        let submit = focused && keys::submit(ui.ctx(), input_id, draft, lists);
        let mut sent = false;
        let mut clicks = actions::Clicks::default();
        let mut selection = None;
        field_frame(ui, &self.theme, focused, chat).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = design::UNIT;
            let input = draft_input(ui, draft, input_id, focus, chat);
            if trusted {
                skill_picker::show(&input, draft, &slash);
                let files = (!self.files.is_empty()).then_some(self.files.as_slice());
                file_picker::show(&input, draft, files);
            }
            let can_send = trusted && !queue_full && !draft.trim().is_empty();
            let spec = actions::Row {
                phase,
                draft: match (can_send, queue_full) {
                    (true, _) => actions::Draft::Sendable,
                    (false, true) => actions::Draft::QueueFull,
                    (false, false) => actions::Draft::Blocked,
                },
                allow_file: trusted && slot == 0,
                compact_context: compact_context.as_deref(),
                starters: trusted && phase == AcpPhase::Idle && draft.is_empty(),
            };
            clicks = actions::row(
                ui,
                &self.theme,
                |ui| {
                    if let Some(activity) = &activity {
                        activity.show(ui, self.theme.weak_text, self.theme.text);
                    } else {
                        let enabled = trusted && phase == AcpPhase::Idle;
                        selection = model_menu.as_ref().and_then(|m| m.show(ui, enabled));
                    }
                },
                &spec,
            );
            sent = can_send && (submit || clicks.send);
            if clicks.skills {
                "/".clone_into(draft);
                skill_picker::restore_focus(ui.ctx(), input_id, draft);
            }
        });
        let listing = file_picker::active(ui.ctx(), input_id, draft).is_some();
        let slashing = skill_picker::active(draft);
        if sent {
            let prompt = std::mem::take(draft);
            self.send_acp_prompt(&prompt);
        }
        self.follow_lists(ui, input_id, listing, slashing);
        if clicks.stop {
            self.cancel_active_acp();
        }
        if let Some(action) = queued
            && self.apply_queue_action(slot, action)
            && let Some(state) = self.agent.acp.slot_mut(slot)
        {
            skill_picker::restore_focus(ui.ctx(), input_id, state.draft);
        }
        if let Some(selection) = selection {
            self.apply_model_action(slot, selection);
        }
        self.finish_context_control(clicks.context, phase, compact_context.is_some(), input_id);
    }

    /// Lists the workspace's files each time an `@` list opens, as Quick Open does.
    fn follow_lists(&self, ui: &Ui, input_id: egui::Id, listing: bool, slashing: bool) {
        let id = input_id.with("file-list-open");
        let was = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        if listing && !was {
            self.request_workspace_files();
        }
        if !listing {
            picker::closed(ui, input_id.with("file-list"));
        }
        if !slashing {
            picker::closed(ui, input_id.with("slash-list"));
        }
        ui.data_mut(|d| d.insert_temp(id, listing));
    }

    fn finish_context_control(
        &mut self,
        context: Option<egui::Response>,
        phase: AcpPhase,
        compact: bool,
        input_id: egui::Id,
    ) {
        if phase == AcpPhase::Cancelling {
            if context.is_some_and(|button| button.clicked()) {
                self.disconnect_stopping_chat();
            }
        } else {
            self.handle_context_button(context, compact, input_id);
        }
    }

    fn handle_context_button(
        &mut self,
        context: Option<egui::Response>,
        compact: bool,
        input_id: egui::Id,
    ) {
        if let Some(button) = context {
            if compact {
                if button.clicked() {
                    self.remove_editor_context();
                }
            } else {
                self.open_file_reference_menu(&button, input_id);
            }
        }
    }
}

fn draft_input(
    ui: &mut Ui,
    draft: &mut String,
    input_id: egui::Id,
    focus: bool,
    chat: egui::Id,
) -> egui::Response {
    let hint = if ui.available_width() < 4.0 * design::TAB_MIN {
        "Message…"
    } else {
        "Message the agent · / for skills and commands · @ for files"
    };
    let empty = draft.is_empty();
    let edit = TextEdit::multiline(draft)
        .id(input_id)
        .margin(egui::Margin::ZERO)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(egui::Frame::NONE)
        .return_key(keys::NEW_LINE)
        .hint_text(hint);
    let input_height = (ui.available_height() - design::BUTTON - design::UNIT).max(0.0);
    let input = tiny_ui::scroll::vertical()
        .id_salt(input_id.with("draft-scroll"))
        .min_scrolled_height(0.0)
        .scroll_bar_visibility(if empty {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        } else {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        })
        .max_height(input_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // A steady caret keeps a focused, completed chat asleep until the next input.
            ui.visuals_mut().text_cursor.blink = false;
            ui.add(edit)
        })
        .inner;
    ui.ctx().accesskit_node_builder(input.id, |node| {
        node.set_label("Message the agent");
    });
    let measured = input.rect.height();
    let changed = ui.data_mut(|d| {
        let key = chat.with("draft-height");
        if d.get_temp::<f32>(key) == Some(measured) {
            return false;
        }
        d.insert_temp(key, measured);
        true
    });
    if changed && !draft.is_empty() {
        ui.ctx().request_repaint();
    }
    publish_button(ui.ctx(), "acp-input", input.rect.intersect(ui.clip_rect()));
    if focus {
        input.request_focus();
    }
    input
}

fn field_frame(ui: &Ui, colors: &theme::Theme, focused: bool, chat: egui::Id) -> egui::Frame {
    let fill = design::raised_fill(ui);
    let border = if focused {
        theme::mix(fill, colors.accent, 0.80)
    } else {
        theme::mix(fill, colors.text, 0.22)
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(LINE, border))
        .corner_radius(design::RADIUS_BUBBLE)
        .inner_margin(composer_margin(ui, chat))
}

fn composer_margin(ui: &Ui, chat: egui::Id) -> egui::Margin {
    let inset = if ui.available_width() < 2.0 * design::TAB_MIN {
        design::PAD / 2
    } else if ui.available_width() < design::TAB_MAX {
        design::PAD
    } else {
        design::PAD + design::PAD / 2
    };
    let margin_y = if ui.available_height() < height(ui, false, chat) {
        0
    } else {
        INNER_Y
    };
    egui::Margin::symmetric(inset, margin_y)
}

#[cfg(test)]
mod interaction_tests;
