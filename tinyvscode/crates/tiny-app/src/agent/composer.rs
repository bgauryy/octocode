//! A compact chat footer. Long drafts scroll independently from its actions and transcript.
use std::sync::Arc;

use eframe::egui::{self, Ui};
use tiny_core::config::AgentKind;

use super::acp::AcpPhase;
use super::acp::queue::MAX_QUEUED;
use crate::app::App;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme};
mod actions;
#[cfg(any(test, feature = "scripted"))]
pub(super) mod design_lab;
mod field;
use field::{draft_input, field_frame};
mod file_picker;
pub(super) use file_picker::reference;
mod keys;
pub(super) use keys::{NEW_LINE, SEND};
mod picker;
pub(super) mod queue_rows;
mod skill_picker;
pub(super) use picker::Look;
pub(super) use skill_picker::Slash;

const INNER_Y: i8 = 6;
const LINE: f32 = design::HAIRLINE;

/// The status the footer shows for the visible turn, if any.
fn turn_activity<'a>(
    ui: &Ui,
    chat: egui::Id,
    phase: AcpPhase,
    (awaiting, elapsed): (
        Option<tiny_core::agent::acp::PromptKind>,
        Option<std::time::Duration>,
    ),
    entries: &'a [super::ChatEntry],
) -> Option<super::activity_label::Activity<'a>> {
    let frame = ui.ctx().cumulative_frame_nr();
    let visible_thought =
        ui.data(|d| d.get_temp::<u64>(chat.with("visible-thinking")) == Some(frame));
    let activity = super::activity_label::current(phase, awaiting, entries, visible_thought)?
        .with_elapsed(elapsed);
    if activity.ticks() {
        // The seconds count needs one frame a second, and only while it shows.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs(1));
    }
    Some(activity)
}

/// What the footer's controls asked for in one frame.
struct Footer {
    /// The attachments of a message Up brought back.
    recalled: Option<crate::agent::acp::queue::Attachments>,
    stop: bool,
    /// Alt/Option+Enter while a turn runs.
    steer: bool,
    queued: Option<queue_rows::QueueAction>,
    context: Option<egui::Response>,
    phase: AcpPhase,
    compact: bool,
}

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

/// Reads the `/` and `@` lists' keys before the draft's text field does. Returns whether a
/// list is open, so Enter takes its row instead of sending.
pub(super) fn list_keys(
    ctx: &egui::Context,
    input: egui::Id,
    draft: &mut String,
    (slash, files): (&Slash<'_>, &Arc<[String]>),
) -> bool {
    !tiny_ui::input::composing(ctx, input)
        && (skill_picker::keys(ctx, input, draft, slash)
            || file_picker::keys(ctx, input, draft, files))
}

/// Draws the `/` and `@` lists above the draft. `files` is `None` until the workspace's file
/// list has arrived.
pub(super) fn show_lists(
    ui: &Ui,
    input: &egui::Response,
    look: &Look,
    draft: &mut String,
    (slash, files): (&Slash<'_>, Option<&Arc<[String]>>),
) {
    skill_picker::show(ui, input, look, draft, slash);
    file_picker::show(ui, input, look, draft, files);
}

/// Whether the `@` list and the `/` list are open for this draft.
pub(super) fn lists_open(ctx: &egui::Context, input: egui::Id, draft: &str) -> (bool, bool) {
    (
        file_picker::active(ctx, input, draft).is_some(),
        skill_picker::active(draft),
    )
}

impl App {
    pub(super) fn direct_chat_profile(&self) -> Option<(String, String)> {
        let id = self.current_profile_name()?;
        let profile = self.config.agent.profiles.get(id)?;
        if profile.kind != AgentKind::Api {
            return None;
        }
        let model = profile
            .default_model
            .as_ref()
            .or_else(|| profile.models.first());
        // The header's profile pill names the profile; the model control names only the model.
        Some((
            id.to_owned(),
            model.map_or_else(|| id.to_owned(), Clone::clone),
        ))
    }

    pub(super) fn chat_slot_root(&self, slot: usize) -> &std::path::Path {
        slot.checked_sub(1)
            .and_then(|index| self.agent.acp.worktree_slots.get(index))
            .map_or(self.root.as_path(), |state| {
                state.sandbox.worktree_path.as_path()
            })
    }

    /// The footer of a chat. A message is accepted in every phase: it goes now when the agent
    /// is idle and waits in the queue above the field otherwise.
    pub(super) fn draw_acp_composer(&mut self, ui: &mut Ui, chat: egui::Id) {
        // The chips, the queue rows and the field stack with the gaps their heights count
        // (`context_chip_height`), and no other: the field keeps its padding in every state.
        ui.spacing_mut().item_spacing.y = 0.0;
        let compact_context = self.draw_editor_context(ui);
        let slot = self.agent.acp.clamp_active_slot();
        self.chat_drawn(slot);
        let profile = self
            .current_profile_name()
            .and_then(|id| self.config.agent.profiles.get(id))
            .filter(|p| p.kind == AgentKind::Api);
        let direct = profile.is_some();
        let trusted = !self.restricted && !self.workspace_spec.is_empty();
        let connection = self.agent.acp.connection_id;
        let focus = std::mem::take(&mut self.agent.acp.focus_input);
        let workspace = self.chat_slot_root(slot).to_owned();
        let state = self.agent.acp.slot_mut(slot).expect("clamped slot");
        let size = profile.and_then(|profile| {
            let model = state
                .models
                .as_ref()
                .map(|m| &m.current)
                .or(profile.default_model.as_ref())
                .or_else(|| profile.models.first())?;
            profile.model_windows.get(model).copied()
        });
        let meter =
            super::context_meter::for_model(state.turn.context(), size, state.entries.is_empty());
        let (draft, phase) = (state.draft, *state.phase);
        let queued = queue_rows::show(ui, &self.theme, state.queue, phase);
        let queue_full = state.queue.len() >= MAX_QUEUED;
        let awaiting = state.pending.first().map(|p| p.kind);
        let elapsed = state.turn.elapsed(std::time::Instant::now());
        let activity = turn_activity(ui, chat, phase, (awaiting, elapsed), state.entries);
        let input_id = ui.make_persistent_id(("chat-draft", connection, slot));
        let focused = ui.memory(|memory| memory.has_focus(input_id));
        let sessions = state.capabilities.can_compact_session;
        let slash = Slash::new(direct, sessions, &workspace, &self.home);
        let lists = trusted.then_some((&slash, &self.files));
        let busy = phase == AcpPhase::Busy;
        let asked = keys::submit(ui.ctx(), input_id, draft, lists, (focused, busy));
        let recalled = (asked == keys::Asked::Recall)
            .then(|| state.queue.recall(draft))
            .flatten();
        let mut sent = false;
        let mut clicks = actions::Clicks::default();
        let field = field_frame(ui, &self.theme, focused, chat).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = design::UNIT;
            let input = draft_input(ui, draft, input_id, focus, chat);
            if trusted {
                let files = (!self.files.is_empty()).then_some(&self.files);
                show_lists(ui, &input, &Look::of(&self.theme), draft, (&slash, files));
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
                meter,
            };
            clicks = actions::row(
                ui,
                &self.theme,
                // The model lives in the chat header; the row says what the turn does.
                activity.as_ref(),
                &spec,
            );
            sent = can_send && (asked == keys::Asked::Send || clicks.send);
            if let Some(start) = clicks.start {
                start.clone_into(draft);
                skill_picker::restore_focus(ui.ctx(), input_id, draft);
            }
        });
        let open_lists = lists_open(ui.ctx(), input_id, draft);
        if sent {
            let prompt = std::mem::take(draft);
            self.send_acp_prompt(&prompt);
        }
        let attach = (slot == 0 && trusted).then_some((focused, field.response.rect));
        self.follow_lists(ui, input_id, open_lists, attach);
        self.finish_footer(
            ui,
            (slot, input_id),
            Footer {
                recalled,
                stop: clicks.stop || asked == keys::Asked::Stop,
                steer: asked == keys::Asked::Steer,
                queued,
                context: clicks.context,
                phase,
                compact: compact_context.is_some(),
            },
        );
    }

    /// Applies what the footer's controls asked for once the frame is drawn.
    fn finish_footer(&mut self, ui: &Ui, (slot, input_id): (usize, egui::Id), footer: Footer) {
        if let Some(attachments) = footer.recalled
            && let Some(mut state) = self.agent.acp.slot_mut(slot)
        {
            state.give_back_attachments(attachments);
            skill_picker::restore_focus(ui.ctx(), input_id, state.draft);
        }
        if footer.stop {
            self.cancel_active_acp();
        }
        if footer.steer {
            self.steer_draft(slot);
        }
        if let Some(action) = footer.queued
            && self.apply_queue_action(slot, action)
            && let Some(state) = self.agent.acp.slot_mut(slot)
        {
            skill_picker::restore_focus(ui.ctx(), input_id, state.draft);
        }
        self.finish_context_control(footer.context, footer.phase, footer.compact, input_id);
    }

    /// Lists the workspace's files each time an `@` list opens, as Quick Open does.
    /// Also takes an image pasted into the focused root draft and files dropped onto it.
    pub(super) fn follow_lists(
        &mut self,
        ui: &Ui,
        input_id: egui::Id,
        (listing, slashing): (bool, bool),
        attach: Option<(bool, egui::Rect)>,
    ) {
        if let Some((focused, rect)) = attach {
            if focused {
                self.take_pasted_images(ui.ctx());
            }
            self.composer_drop_zone(ui, rect);
        }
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

    /// **Add context (@)**: starts an `@` word at the end of the draft, which opens the file
    /// list.
    fn start_reference(&mut self, input_id: egui::Id) {
        let slot = self.agent.acp.clamp_active_slot();
        let Some(s) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if !s.draft.is_empty() && !s.draft.ends_with(char::is_whitespace) {
            s.draft.push(' ');
        }
        s.draft.push('@');
        let caret = s.draft.chars().count();
        file_picker::set_caret(&self.ctx, input_id, caret);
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
                if button.clicked() {
                    self.start_reference(input_id);
                }
                // A right click still lists the open files.
                self.open_file_reference_menu(&button, input_id);
            }
        }
    }
}

#[cfg(test)]
mod interaction_tests;
