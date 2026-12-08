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
    pub(super) fn draw_acp_composer(&mut self, ui: &mut Ui) {
        let slot = self.agent.acp.clamp_active_slot();
        let profile = self.current_profile_name().map(str::to_owned);
        let label = profile.as_deref().and_then(|id| {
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
        });
        let trusted = !self.restricted && !self.workspace_spec.is_empty();
        let connection = self.agent.acp.connection_id;
        let focus = std::mem::take(&mut self.agent.acp.focus_input);
        let (draft, phase, agent) = if slot == 0 {
            let acp = &mut self.agent.acp;
            (&mut acp.draft, acp.phase, &acp.capabilities.agent_name)
        } else {
            let acp = &mut self.agent.acp.worktree_slots[slot - 1];
            (&mut acp.draft, acp.phase, &acp.capabilities.agent_name)
        };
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
        let inset = if ui.available_width() < design::TAB_MAX {
            design::PAD
        } else {
            design::PAD + 4
        };
        let mut sent = false;
        let mut cancelled = false;
        let mut context = None;
        egui::Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(LINE, border))
            .corner_radius(design::RADIUS * 3)
            .inner_margin(egui::Margin::symmetric(inset, INNER_Y))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = design::UNIT;
                let edit = TextEdit::multiline(draft)
                    .id(input_id)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE)
                    .hint_text("Ask about this workspace…");
                let input = ScrollArea::vertical()
                    .id_salt(("draft-scroll", connection, slot))
                    .min_scrolled_height(design::COMPOSER_TEXT_MAX)
                    .max_height(design::COMPOSER_TEXT_MAX)
                    .auto_shrink([false, false])
                    .show(ui, |ui| ui.add(edit))
                    .inner;
                publish_button(ui.ctx(), "acp-input", input.rect);
                if focus {
                    input.request_focus();
                }
                let can_send = trusted && phase == AcpPhase::Idle && !draft.trim().is_empty();
                sent = submit && can_send;
                let busy = phase == AcpPhase::Busy;
                let (clicked, add_file) = action_row(
                    ui,
                    &self.theme,
                    label.as_deref().unwrap_or(agent),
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
        if let Some(button) = context {
            self.open_file_reference_menu(&button, input_id);
        }
    }
}

fn action_row(
    ui: &mut Ui,
    colors: &theme::Theme,
    caption: &str,
    busy: bool,
    can_send: bool,
    allow_file: bool,
) -> (bool, Option<egui::Response>) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), design::BUTTON),
        Layout::right_to_left(Align::Center),
        |ui| {
            let action = if busy { "Stop" } else { "Send" };
            let text = if busy {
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
                        design::TAB_MIN - 2.0 * design::UNIT,
                        design::BUTTON,
                    ));
            let response = ui
                .add_enabled(busy || can_send, button)
                .on_hover_text(if busy {
                    "Stop this response"
                } else {
                    "Send (Cmd/Ctrl+Enter)"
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
                    if !caption.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(caption)
                                    .size(design::SMALL)
                                    .color(colors.weak_text),
                            )
                            .truncate(),
                        )
                        .on_hover_text(caption);
                    }
                    add
                })
                .inner;
            (response.clicked(), context)
        },
    )
    .inner
}
