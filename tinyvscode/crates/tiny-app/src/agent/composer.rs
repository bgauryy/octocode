//! A compact chat footer. Long drafts scroll independently from its actions and transcript.
use eframe::egui::{self, Key, ScrollArea, Stroke, TextEdit, Ui};
use tiny_core::config::AgentKind;

use super::acp::AcpPhase;
use crate::app::App;
use crate::shell::smoke::publish_button;
use tiny_ui::{design, theme};
mod actions;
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
        let model_menu =
            if profile.is_some() || state.modes.is_some() || state.cache_policies.is_some() {
                Some(super::session_model::Menu {
                    model: profile.is_some().then_some(state.models.as_ref()).flatten(),
                    mode: state.modes.as_ref(),
                    cache: state.cache_policies.as_ref(),
                    offline: profile.is_some() && slot == 0 && state.client.is_none(),
                    caption: profile.as_ref().map(|(_, c)| c.as_str()),
                    workspace: profile
                        .as_ref()
                        .map(|(id, _)| (workspace.as_path(), id.as_str())),
                    open_on_arrival: open_model_menu,
                })
            } else {
                None
            };
        let (draft, phase) = (state.draft, *state.phase);
        let frame = ui.ctx().cumulative_frame_nr();
        let visible_thought =
            ui.data(|d| d.get_temp::<u64>(chat.with("visible-thinking")) == Some(frame));
        let awaiting_prompt = state.pending.first().map(|p| p.kind);
        let activity =
            super::activity_label::current(phase, awaiting_prompt, state.entries, visible_thought);
        let can_start_prompt = state.session_id.is_some() || state.client.is_none();
        let input_id = ui.make_persistent_id(("chat-draft", connection, slot));
        let focused = ui.memory(|memory| memory.has_focus(input_id));
        let skills_enabled = trusted && phase == AcpPhase::Idle;
        if focused && skills_enabled {
            skill_picker::keys(ui.ctx(), input_id, draft, direct);
        }
        let submit = focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        let mut sent = false;
        let mut cancelled = false;
        let mut selection = None;
        let mut context = None;
        field_frame(ui, &self.theme, focused, chat).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = design::UNIT;
            let input = draft_input(ui, draft, input_id, focus, chat);
            if skills_enabled {
                skill_picker::show(
                    &input,
                    draft,
                    &workspace,
                    &self.home,
                    direct,
                    ui.available_width(),
                );
            }
            let can_send =
                trusted && can_start_prompt && phase == AcpPhase::Idle && !draft.trim().is_empty();
            sent = submit && can_send;
            let (clicked, add_file) = actions::row(
                ui,
                &self.theme,
                |ui| {
                    if let Some(activity) = &activity {
                        activity.show(ui, self.theme.weak_text, self.theme.text);
                    } else {
                        selection = model_menu.as_ref().and_then(|m| m.show(ui, skills_enabled));
                    }
                },
                phase,
                can_send,
                trusted && slot == 0,
                compact_context.as_deref(),
            );
            context = add_file;
            if clicked {
                cancelled = phase == AcpPhase::Busy;
                sent = can_send;
            }
        });
        if sent {
            let prompt = std::mem::take(draft);
            self.send_acp_prompt(&prompt);
        } else if cancelled {
            self.cancel_active_acp();
        }
        if let Some(selection) = selection {
            self.apply_model_action(slot, selection);
        }
        if phase == AcpPhase::Cancelling {
            if context.is_some_and(|button| button.clicked()) {
                self.disconnect_stopping_chat();
            }
        } else {
            self.handle_context_button(context, compact_context.is_some(), input_id);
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
        "Message the agent · / for skills"
    };
    let empty = draft.is_empty();
    let edit = TextEdit::multiline(draft)
        .id(input_id)
        .margin(egui::Margin::ZERO)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(egui::Frame::NONE)
        .hint_text(hint);
    let input_height = (ui.available_height() - design::BUTTON - design::UNIT).max(0.0);
    let input = ScrollArea::vertical()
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
mod interaction_tests {
    use super::*;
    use crate::shell::smoke::button_rect;

    #[test]
    fn chat_accessibility_keeps_a_name_while_typing() {
        for text in ["", "A draft"] {
            let ctx = tiny_ui::typeface::test_context();
            ctx.enable_accesskit();
            let id = egui::Id::NULL.with("draft");
            let mut draft = text.to_owned();
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                draft_input(ui, &mut draft, id, false, id);
            });
            frame.textures_delta.clear();
            let tree = frame.platform_output.accesskit_update.unwrap();
            let (_, input) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::Role::MultilineTextInput)
                .unwrap();
            assert_eq!(input.label(), Some("Message the agent"));
        }
    }

    #[test]
    fn stop_keeps_its_position_until_cancellation_settles() {
        let home = super::super::tests::tmp_dir();
        let root = super::super::tests::tmp_dir();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let ctx = tiny_ui::typeface::test_context();
        let rect = |app: &mut App, phase, label| {
            app.agent.acp.phase = phase;
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.draw_acp_composer(ui, egui::Id::NULL.with("test-chat"));
            });
            output.drop_without_applying_deltas();
            button_rect(&ctx, label).expect("primary action")
        };
        let stopping = rect(&mut app, AcpPhase::Busy, "Stop");
        assert_eq!(rect(&mut app, AcpPhase::Cancelling, "Stop"), stopping);
        assert_eq!(rect(&mut app, AcpPhase::Idle, "Send"), stopping);
    }

    #[test]
    fn draft_grows_with_wrapped_lines_without_moving_actions_on_the_first_letter() {
        let ctx = tiny_ui::typeface::test_context();
        let key = egui::Id::NULL.with("wrap-draft");
        let render = |text: &str| {
            let mut draft = text.to_owned();
            let mut next = 0.0;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(230.0, 180.0));
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    let before = height(ui, !draft.is_empty(), key);
                    ui.set_max_height(before);
                    draft_input(ui, &mut draft, key.with("input"), false, key);
                    next = height(ui, !draft.is_empty(), key);
                },
            );
            output.drop_without_applying_deltas();
            next
        };
        let single = render("");
        assert!((render("a") - single).abs() < f32::EPSILON);
        let wrapped = render(&"workspace ".repeat(8));
        let many = render(&"workspace ".repeat(128));
        assert!(single < wrapped && wrapped <= many);
        assert!((render(&"workspace ".repeat(256)) - many).abs() < f32::EPSILON);
        assert!((render("") - single).abs() < f32::EPSILON);
    }
}
