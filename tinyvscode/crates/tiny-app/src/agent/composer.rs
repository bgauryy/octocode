//! A fixed-height chat footer. The draft scrolls independently from its actions and transcript.
use eframe::egui::{self, Align, Key, Layout, RichText, ScrollArea, Stroke, TextEdit, Ui, Vec2};
use tiny_config::AgentKind;

use super::acp::AcpPhase;
use crate::app::App;
use crate::look::{design, icons, theme};
use crate::shell::smoke::publish_button;

const INNER_Y: i8 = design::PAD;
const LINE: f32 = 1.0;
pub(super) const HEIGHT: f32 =
    design::COMPOSER_TEXT_MAX + design::UNIT + design::BUTTON + 2.0 * (INNER_Y as f32 + LINE);

impl App {
    fn configured_chat_label(&self) -> Option<String> {
        let profile = self.current_profile_name().map(str::to_owned);
        profile.as_deref().and_then(|id| {
            let profile = self.config.agent.profiles.get(id)?;
            let model = matches!(profile.kind, AgentKind::Api | AgentKind::Codex)
                .then(|| {
                    profile
                        .default_model
                        .as_ref()
                        .or_else(|| profile.models.first())
                })
                .flatten();
            Some(model.map_or_else(|| id.to_owned(), |model| format!("{id} · {model}")))
        })
    }

    fn model_picker_source(&self, slot: usize) -> Option<(std::path::PathBuf, String)> {
        let profile_id = self.current_profile_name()?;
        let root = match slot.checked_sub(1) {
            Some(index) => {
                &self
                    .agent
                    .acp
                    .worktree_slots
                    .get(index)?
                    .sandbox
                    .worktree_path
            }
            None => &self.root,
        };
        Some((root.clone(), profile_id.to_owned()))
    }

    pub(super) fn draw_acp_composer(&mut self, ui: &mut Ui) {
        let slot = self.agent.acp.clamp_active_slot();
        let label = self.configured_chat_label();
        let trusted = !self.restricted && !self.workspace_spec.is_empty();
        let connection = self.agent.acp.connection_id;
        let focus = std::mem::take(&mut self.agent.acp.focus_input);
        let workspace_profile = self.model_picker_source(slot);
        let state = self.agent.acp.slot_mut(slot).expect("clamped slot");
        let (draft, phase, agent, model) = (
            state.draft,
            *state.phase,
            &state.capabilities.agent_name,
            state.models.as_ref(),
        );
        let can_start_prompt = state.session_id.is_some() || state.client.is_none();
        let input_id = ui.make_persistent_id(("chat-draft", connection, slot));
        let focused = ui.memory(|memory| memory.has_focus(input_id));
        let submit = focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        let border = if focused {
            self.theme.accent
        } else {
            self.theme.border
        };
        let fill = theme::mix(self.theme.panel, self.theme.text, 0.085);
        let margin = composer_margin(ui);
        let mut sent = false;
        let mut cancelled = false;
        let mut selection = None;
        let mut context = None;
        egui::Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(LINE, border))
            .corner_radius(design::RADIUS * 3)
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = design::UNIT;
                let edit = TextEdit::multiline(draft)
                    .id(input_id)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE)
                    .hint_text("Ask about this workspace…");
                let input_height = (ui.available_height() - design::BUTTON - design::UNIT)
                    .clamp(0.0, design::COMPOSER_TEXT_MAX);
                let input = ScrollArea::vertical()
                    .id_salt(("draft-scroll", connection, slot))
                    .min_scrolled_height(0.0)
                    .max_height(input_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| ui.add(edit))
                    .inner;
                publish_button(ui.ctx(), "acp-input", input.rect);
                if focus {
                    input.request_focus();
                }
                let can_send = trusted
                    && can_start_prompt
                    && phase == AcpPhase::Idle
                    && !draft.trim().is_empty();
                sent = submit && can_send;
                let busy = phase == AcpPhase::Busy;
                let (clicked, add_file) = action_row(
                    ui,
                    &self.theme,
                    |ui| {
                        selection = super::session_model::picker(
                            ui,
                            model,
                            label.as_deref().unwrap_or(agent),
                            self.theme.weak_text,
                            trusted && phase == AcpPhase::Idle,
                            workspace_profile
                                .as_ref()
                                .map(|(root, id)| (root.as_path(), id.as_str())),
                        );
                    },
                    busy,
                    can_send,
                    trusted && slot == 0,
                );
                context = add_file;
                if clicked {
                    cancelled = busy;
                    sent = !busy;
                }
            });
        if sent {
            let prompt = std::mem::take(draft);
            self.send_acp_prompt(&prompt);
        } else if cancelled {
            self.cancel_active_acp();
        }
        if let Some(value) = selection {
            self.choose_chat_model(slot, &value);
        }
        if let Some(button) = context {
            self.open_file_reference_menu(&button, input_id);
        }
    }
}

fn composer_margin(ui: &Ui) -> egui::Margin {
    let inset = if ui.available_width() < 2.0 * design::TAB_MIN {
        design::PAD / 2
    } else if ui.available_width() < design::TAB_MAX {
        design::PAD
    } else {
        design::PAD + 4
    };
    let margin_y = if ui.available_height() < HEIGHT {
        0
    } else {
        INNER_Y
    };
    egui::Margin::symmetric(inset, margin_y)
}

fn action_row(
    ui: &mut Ui,
    colors: &theme::Theme,
    caption: impl FnOnce(&mut Ui),
    busy: bool,
    can_send: bool,
    allow_file: bool,
) -> (bool, Option<egui::Response>) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), design::BUTTON),
        Layout::right_to_left(Align::Center),
        |ui| {
            let action = if busy { "Stop" } else { "Send" };
            let narrow = ui.available_width() < 3.0 * design::TAB_MIN;
            ui.spacing_mut().item_spacing.x = if narrow {
                design::UNIT
            } else {
                2.0 * design::UNIT
            };
            let text = if narrow && !busy {
                icons::AHEAD.to_owned()
            } else if busy {
                action.to_owned()
            } else {
                format!("{action} {}", icons::AHEAD)
            };
            let fill = if busy { colors.text } else { colors.accent };
            let button =
                egui::Button::new(RichText::new(text).strong().color(theme::readable_on(fill)))
                    .fill(fill)
                    .corner_radius(design::RADIUS * 2)
                    .min_size(Vec2::new(
                        if narrow {
                            design::BUTTON
                        } else {
                            design::TAB_MIN - 2.0 * design::UNIT
                        },
                        design::BUTTON,
                    ));
            let response = ui
                .add_enabled(busy || can_send, button)
                .on_hover_text(if busy {
                    "Stop this response"
                } else {
                    "Send (Cmd/Ctrl+Enter)"
                });
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, busy || can_send, action)
            });
            publish_button(ui.ctx(), action, response.rect);
            let context = ui
                .with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let add = allow_file.then(|| {
                        let button = ui.add(design::IconButton::new(
                            icons::NEW,
                            "Reference an open file",
                        ));
                        publish_button(ui.ctx(), "Reference an open file", button.rect);
                        button
                    });
                    caption(ui);
                    add
                })
                .inner;
            (response.clicked(), context)
        },
    )
    .inner
}
