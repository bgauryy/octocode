//! `ACP` v1 conversation stream, permission cards, worktree slot tabs, and prompt composer inside
//! the Agent panel.

use std::sync::Arc;

use eframe::egui::{self, Ui};

use super::acp::AcpPhase;
use super::transcript::draw_entries;
use crate::app::App;
use crate::markdown::view::fence_path;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, icons};

const CHAT_MEASURE: f32 = 680.0;

impl App {
    pub(crate) fn agent_chat_body(&mut self, ui: &mut Ui) {
        if self.restricted && ui.button("Review workspace trust in Settings").clicked() {
            self.actions.push(crate::app::Action::OpenSettings);
        }
        self.chat_tab_strip(ui);
        // A wide chat keeps its history beside the conversation: that panel takes its side
        // first, so the cards stand in the column of the turns they ask about. A narrow one
        // shows the history in place of the conversation, with the cards still above it.
        let beside = ui.available_width() >= super::sessions_view::SIDE_BY_SIDE;
        if !beside {
            self.pending_permissions(ui);
        }
        if self.session_navigation(ui) {
            return;
        }
        if beside {
            self.pending_permissions(ui);
        }
        self.draw_slot_bar(ui);

        let active_slot = self.agent.acp.clamp_active_slot();
        let bounds = ui.available_rect_before_wrap();
        let scroll_id = self.chat_scroll_id(ui, active_slot);
        let (transcript, composer) =
            chat_regions(bounds, self.chat_footer_height(ui, active_slot, scroll_id));
        let languages = Arc::clone(&self.languages);
        let language_of = |tag: &str| languages.shared(&fence_path(tag));
        let theme = self.theme.clone();
        let (changes, extras) = self.turn_tail(active_slot);
        let (mut change_clicks, mut retry_now) = (super::changes::Clicks::default(), false);

        let mut clicked_target: Option<(String, Option<u32>, bool)> = None;

        let (show_starters, suggested) = self.chat_starter(active_slot);
        let mut starter = None;
        let mut content = self.chat_content(active_slot);
        let mut reader = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(scroll_id)
                .max_rect(transcript),
        );
        set_chat_type(&mut reader, bounds.width());
        reader.visuals_mut().hyperlink_color = self.theme.link;
        reader.shrink_clip_rect(transcript);
        super::transcript::scroll::show(&mut reader, scroll_id, !show_starters, |ui| {
            let (entries, phase, omitted, awaiting_approval) = if active_slot == 0 {
                (
                    &mut self.agent.acp.entries,
                    self.agent.acp.phase,
                    self.agent.acp.omitted_entries,
                    !self.agent.acp.pending.is_empty(),
                )
            } else {
                let wt = &mut self.agent.acp.worktree_slots[active_slot - 1];
                (
                    &mut wt.entries,
                    wt.phase,
                    wt.omitted_entries,
                    !wt.pending.is_empty(),
                )
            };
            if show_starters {
                starter = super::empty_chat::show(ui, suggested.as_deref());
            }
            draw_entries(
                ui,
                entries,
                super::transcript::TurnDisplay {
                    omitted,
                    scroll_id,
                    phase,
                    can_animate_thought: phase == AcpPhase::Busy && !awaiting_approval,
                },
                &language_of,
                &theme,
                &mut content,
                &mut clicked_target,
            );
            if let Some(extras) = &extras {
                retry_now = super::transcript::footer::show(ui, extras, &theme);
            }
            // At the end of a settled turn: what the agent changed, to review or undo.
            if phase == AcpPhase::Idle && !changes.is_empty() {
                change_clicks = changes.show(ui, &theme);
            }
        });

        self.apply_change_clicks(change_clicks);
        self.apply_turn_requests(active_slot, retry_now);
        if let Some(url) = content.clicked.as_deref() {
            match content.folder.action(url) {
                Ok(action) => self.actions.push(action),
                Err(e) => self.notify(format!("Could not open chat link. {e}"), true),
            }
        }
        if let Some(prompt) = starter
            && let Some(s) = self.agent.acp.slot_mut(active_slot)
        {
            *s.draft = prompt;
            self.agent.acp.focus_input = true;
        }
        if let Some((path, line, prefer_diff)) = clicked_target {
            self.open_chat_target(active_slot, &path, line, prefer_diff);
        }

        let mut footer = ui.new_child(egui::UiBuilder::new().max_rect(composer));
        footer.shrink_clip_rect(composer);
        self.draw_acp_composer(&mut footer, scroll_id);
        note_chat_focus(ui, bounds);
        ui.advance_cursor_after_rect(bounds);
    }

    fn chat_footer_height(&mut self, ui: &Ui, slot: usize, chat: egui::Id) -> f32 {
        let has_draft = self
            .agent
            .acp
            .slot_mut(slot)
            .is_some_and(|state| !state.draft.is_empty());
        super::composer::height(ui, has_draft, chat) + self.context_chip_height()
    }

    fn chat_starter(&mut self, active_slot: usize) -> (bool, Option<String>) {
        let show = !self.restricted
            && !self.workspace_spec.is_empty()
            && self.agent.acp.slot_mut(active_slot).is_some_and(|slot| {
                *slot.phase == AcpPhase::Idle && slot.entries.is_empty() && slot.draft.is_empty()
            });
        let file = (show && active_slot == 0)
            .then(|| self.suggested_chat_file())
            .flatten();
        (show, file)
    }

    fn chat_content(&self, active_slot: usize) -> crate::markdown::chat::ChatContent {
        let folder = if active_slot == 0 {
            crate::markdown::chat::Folder::Workspace(Arc::clone(&self.agent.roots))
        } else {
            crate::markdown::chat::Folder::Worktree(
                self.agent.acp.worktree_slots[active_slot - 1]
                    .sandbox
                    .worktree_path
                    .clone(),
            )
        };
        crate::markdown::chat::ChatContent {
            folder,
            clicked: None,
        }
    }

    fn pending_permissions(&mut self, ui: &mut Ui) {
        let slot = self.agent.acp.clamp_active_slot();
        if self
            .agent
            .acp
            .slot_mut(slot)
            .is_none_or(|state| state.pending.is_empty())
        {
            return;
        }
        // The turn waits on these cards, so they may take all the room above the composer;
        // the transcript gets what is left.
        let bounds = ui.available_rect_before_wrap();
        let footer = self.chat_footer_height(ui, slot, self.chat_scroll_id(ui, slot));
        let (transcript, _) = chat_regions(bounds, footer);
        let Some(state) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        let mut choice = None;
        // The cards stand in the conversation's column: in a wide editor they are as wide
        // as the turns they ask about, not as the window.
        let top = (bounds.top() + f32::from(design::PAD)).min(bounds.bottom());
        let column = egui::Rect::from_x_y_ranges(chat_column(bounds), top..=bounds.bottom());
        let mut cards = ui.new_child(egui::UiBuilder::new().max_rect(column));
        let shown = tiny_ui::scroll::vertical()
            .id_salt(("pending-permissions", slot))
            .max_height((transcript.bottom() - top).max(0.0))
            .min_scrolled_height(0.0)
            .show(&mut cards, |ui| {
                for request in state.pending.iter_mut() {
                    ui.push_id(request.request_id, |ui| {
                        super::transcript::draw_permission_card(
                            ui,
                            request.request_id,
                            request.kind,
                            &request.title,
                            &request.options,
                            &mut request.custom_draft,
                            &mut choice,
                        );
                    });
                }
            });
        publish_button(ui.ctx(), "acp-cards", shown.inner_rect);
        let used = cards.min_rect().bottom().max(top);
        ui.advance_cursor_after_rect(egui::Rect::from_min_max(
            bounds.min,
            egui::pos2(bounds.right(), used),
        ));
        match choice {
            Some(super::transcript::PromptReply::Select(id, option)) => {
                self.answer_active_acp_permission(id, &option);
            }
            Some(super::transcript::PromptReply::Custom(id, text)) => {
                self.answer_active_acp_custom(id, &text);
            }
            None => {}
        }
    }

    fn chat_scroll_id(&self, ui: &Ui, slot: usize) -> egui::Id {
        let session = if slot == 0 {
            &self.agent.acp.session_id
        } else {
            &self.agent.acp.worktree_slots[slot - 1].session_id
        };
        ui.make_persistent_id(("chat-turns", self.agent.acp.connection_id, slot, session))
    }

    fn open_chat_target(&mut self, slot: usize, path: &str, line: Option<u32>, prefer_diff: bool) {
        if slot == 0 {
            self.open_agent_target(path, line, prefer_diff);
        } else if let Some(slot) = self.agent.acp.worktree_slots.get(slot - 1) {
            let full = slot.sandbox.worktree_path.join(path);
            self.open_file_at(&full, line, true);
        }
    }

    fn draw_slot_bar(&mut self, ui: &mut Ui) {
        if self.agent.acp.worktree_slots.is_empty() {
            return;
        }
        let mut close_wt: Option<usize> = None;
        let active_slot = self.agent.acp.clamp_active_slot();
        ui.horizontal(|ui| {
            ui.add_space(f32::from(design::PAD));
            let main_resp = design::tab(
                ui,
                design::TabKind::Panel,
                "Main",
                active_slot == 0,
                false,
                "The agent in this folder",
            )
            .response;
            publish_button(ui.ctx(), "wt-slot:0", main_resp.rect);
            if main_resp.clicked() {
                self.agent.acp.active_slot = 0;
            }
            for (i, slot) in self.agent.acp.worktree_slots.iter().enumerate() {
                let idx = i + 1;
                let label = format!("WT#{idx} ({})", slot.sandbox.id);
                let tab_resp = design::tab(
                    ui,
                    design::TabKind::Panel,
                    &label,
                    active_slot == idx,
                    false,
                    "An agent in its own worktree sandbox",
                )
                .response;
                publish_button(ui.ctx(), &format!("wt-slot:{idx}"), tab_resp.rect);
                if tab_resp.clicked() {
                    self.agent.acp.active_slot = idx;
                }
                let close_resp = ui.add(design::IconButton::new(
                    icons::CLOSE,
                    "Close worktree agent and remove sandbox",
                ));
                publish_button(ui.ctx(), &format!("wt-close:{idx}"), close_resp.rect);
                if close_resp.clicked() {
                    close_wt = Some(i);
                }
            }
        });
        if let Some(slot_idx) = close_wt {
            self.close_worktree_acp_slot(slot_idx);
        }
    }
}

/// Where the chat keeps, each frame, whether a widget inside it has the keyboard focus.
fn chat_focus_id() -> egui::Id {
    egui::Id::NULL.with("chat-has-focus")
}

/// Records whether the focused widget lies inside the chat (`bounds`: transcript and
/// composer), for the keys that act on the chat wherever in it the focus is.
fn note_chat_focus(ui: &Ui, bounds: egui::Rect) {
    let ctx = ui.ctx();
    let inside = ctx
        .memory(egui::Memory::focused)
        .and_then(|id| ctx.read_response(id))
        .is_some_and(|response| bounds.contains_rect(response.rect));
    ctx.data_mut(|data| data.insert_temp(chat_focus_id(), inside));
}

/// Whether a widget of the chat (its transcript, a card, the draft) had the keyboard focus
/// when the chat was last drawn: Esc stops the turn from anywhere in it.
pub(crate) fn chat_has_focus(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(chat_focus_id()))
        .unwrap_or(false)
}

/// Keep conversation text comfortable at editor width and leave the workbench chrome compact.
fn set_chat_type(ui: &mut Ui, width: f32) {
    use egui::TextStyle;

    let body = if width < 480.0 {
        design::TEXT
    } else {
        design::TEXT + 1.0
    };
    let styles = &mut ui.style_mut().text_styles;
    for (style, minimum) in [
        (TextStyle::Body, body),
        (TextStyle::Monospace, body - 1.0),
        (TextStyle::Small, design::SMALL),
    ] {
        if let Some(font) = styles.get_mut(&style) {
            font.size = font.size.max(minimum);
        }
    }
}

/// The columns of the conversation in `bounds`: centered, a comfortable measure wide, with
/// an edge kept at each side. The cards, the transcript and the composer all stand in it.
fn chat_column(bounds: egui::Rect) -> egui::Rangef {
    let edge = if bounds.width() < 400.0 { 8.0 } else { 16.0 };
    let width = (bounds.width() - 2.0 * edge).clamp(0.0, CHAT_MEASURE);
    let left = bounds.center().x - width / 2.0;
    egui::Rangef::new(left, left + width)
}

fn chat_regions(bounds: egui::Rect, composer_height: f32) -> (egui::Rect, egui::Rect) {
    let column = chat_column(bounds);
    let (left, width) = (column.min, column.span());
    let bottom = (bounds.bottom() - 8.0).max(bounds.top());
    let top = (bottom - composer_height).max(bounds.top());
    let composer =
        egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(left + width, bottom));
    let transcript_end = (top - 8.0).max(bounds.top());
    let transcript = egui::Rect::from_min_max(
        egui::pos2(left, (bounds.top() + 10.0).min(transcript_end)),
        egui::pos2(left + width, transcript_end),
    );
    (transcript, composer)
}

#[cfg(test)]
mod tests;
