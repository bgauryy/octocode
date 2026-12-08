//! `ACP` v1 conversation stream, permission cards, and prompt composer inside the Agent panel.

use std::sync::Arc;

use eframe::egui::{self, Color32, Key, RichText, ScrollArea, Stroke, TextEdit, Ui, Vec2};
use tiny_agent::acp::PermissionOption;

use super::acp::{AcpPhase, ChatEntry};
use super::panel::outcome_mark;
use crate::app::App;
use crate::look::design;
use crate::markdown::view::fence_path;
use crate::shell::smoke::publish_button;

impl App {
    pub(crate) fn agent_chat_body(&mut self, ui: &mut Ui) {
        let mut spawn_wt = false;
        ui.horizontal(|ui| {
            ui.add_space(f32::from(design::PAD));
            let main_sel = self.agent.acp.active_slot == 0;
            if ui.selectable_label(main_sel, "Main").clicked() {
                self.agent.acp.active_slot = 0;
            }
            for (i, slot) in self.agent.acp.worktree_slots.iter().enumerate() {
                let idx = i + 1;
                let label = format!("WT#{idx} ({})", slot.sandbox.id);
                if ui
                    .selectable_label(self.agent.acp.active_slot == idx, label)
                    .clicked()
                {
                    self.agent.acp.active_slot = idx;
                }
            }
            if !self.restricted
                && self.agent.acp.worktree_slots.len() < 4
                && ui
                    .small_button("+ Worktree")
                    .on_hover_text("Spawn isolated CoW git-worktree ACP agent slot")
                    .clicked()
            {
                spawn_wt = true;
            }
        });
        if spawn_wt && let Err(err) = self.spawn_worktree_acp_slot() {
            self.fail(err);
        }
        let composer_h = 68.0;
        let stream_h = (ui.available_height() - composer_h - 4.0).max(60.0);
        let languages = Arc::clone(&self.languages);
        let language_of = |tag: &str| languages.shared(&fence_path(tag));
        let (text_col, weak_col, added_col) =
            (self.theme.text, self.theme.weak_text, self.theme.added);

        let mut clicked_target: Option<(String, Option<u32>, bool)> = None;
        let mut perm_choice: Option<(usize, u64, String, String)> = None;

        ui.allocate_ui(Vec2::new(ui.available_width(), stream_h), |ui| {
            ScrollArea::vertical()
                .id_salt("agent-acp-scroll")
                .stick_to_bottom(true)
                .auto_shrink(false)
                .show(ui, |ui| {
                    design::padded(ui, |ui| {
                        if self.agent.acp.entries.is_empty() {
                            let hint = if matches!(
                                self.agent.acp.phase,
                                AcpPhase::Starting | AcpPhase::LoadingSaved
                            ) {
                                "Starting ACP agent…"
                            } else {
                                "Ask the ACP coding agent anything about this workspace."
                            };
                            ui.label(RichText::new(hint).size(design::SMALL).color(weak_col));
                        }
                        for (idx, entry) in self.agent.acp.entries.iter_mut().enumerate() {
                            draw_chat_entry(
                                ui,
                                idx,
                                entry,
                                &language_of,
                                (text_col, weak_col, added_col),
                                &mut clicked_target,
                                &mut perm_choice,
                            );
                            ui.add_space(design::UNIT * 1.5);
                        }
                    });
                });
        });

        if let Some((entry_idx, req_id, opt_id, opt_label)) = perm_choice {
            if let Some(ChatEntry::Permission { chosen, .. }) =
                self.agent.acp.entries.get_mut(entry_idx)
            {
                *chosen = Some(opt_label);
            }
            if let Some(client) = &self.agent.acp.client {
                let _ = client.answer_permission(req_id, Some(&opt_id));
            }
        }
        if let Some((path, line, prefer_diff)) = clicked_target {
            self.open_agent_target(&path, line, prefer_diff);
        }

        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, design::line_color(ui)),
        );
        self.draw_acp_composer(ui);
    }

    fn draw_acp_composer(&mut self, ui: &mut Ui) {
        let mut send_now = false;
        let mut cancel_now = false;
        design::padded(ui, |ui| {
            ui.add_space(design::UNIT);
            let edit = TextEdit::multiline(&mut self.agent.acp.draft)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Ask agent… (Cmd/Ctrl+Enter to send)");
            let resp = ui.add(edit);
            publish_button(ui.ctx(), "acp-input", resp.rect);
            if std::mem::take(&mut self.agent.acp.focus_input) {
                resp.request_focus();
            }
            let cmd_enter =
                resp.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
            if cmd_enter {
                send_now = true;
            }
            ui.horizontal(|ui| {
                let busy = self.agent.acp.phase == AcpPhase::Busy;
                let can_send = !busy && !self.agent.acp.draft.trim().is_empty();
                let send_btn = ui.add_enabled(can_send, egui::Button::new("Send"));
                publish_button(ui.ctx(), "Send", send_btn.rect);
                if send_btn.clicked() {
                    send_now = true;
                }
                if busy {
                    let stop_btn = ui.button("Stop");
                    publish_button(ui.ctx(), "Stop", stop_btn.rect);
                    if stop_btn.clicked() {
                        cancel_now = true;
                    }
                }
            });
        });
        if send_now {
            let text = std::mem::take(&mut self.agent.acp.draft);
            self.send_acp_prompt(&text);
        }
        if cancel_now
            && let (Some(client), Some(sid)) = (&self.agent.acp.client, &self.agent.acp.session_id)
        {
            let _ = client.cancel(sid);
            self.agent.acp.phase = AcpPhase::Idle;
        }
    }
}

fn draw_chat_entry(
    ui: &mut Ui,
    idx: usize,
    entry: &mut ChatEntry,
    language_of: &dyn Fn(&str) -> Option<Arc<crate::editor::highlight::Language>>,
    colors: (Color32, Color32, Color32),
    clicked_target: &mut Option<(String, Option<u32>, bool)>,
    perm_choice: &mut Option<(usize, u64, String, String)>,
) {
    let (text_col, weak_col, added_col) = colors;
    match entry {
        ChatEntry::User(prompt) => {
            egui::Frame::NONE
                .fill(design::hover_fill(ui))
                .inner_margin(design::PAD)
                .corner_radius(design::RADIUS)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(prompt.as_str())
                            .size(design::TEXT)
                            .color(text_col),
                    );
                });
        }
        ChatEntry::Thought { rev, text, view } => {
            ui.collapsing(
                RichText::new("Thinking")
                    .size(design::SMALL)
                    .color(weak_col),
                |ui| {
                    view.show_keyed(ui, *rev, text, language_of);
                },
            );
        }
        ChatEntry::Agent { rev, text, view } => {
            view.show_keyed(ui, *rev, text, language_of);
        }
        ChatEntry::Tool(tool) => {
            let (glyph, tint) = outcome_mark(&tool.outcome, ui, added_col, weak_col);
            let label = match tool.locations.first() {
                Some((p, Some(l))) => format!("{glyph} {} ({p}:{l})", tool.title),
                Some((p, None)) => format!("{glyph} {} ({p})", tool.title),
                None => format!("{glyph} {}", tool.title),
            };
            let btn = ui.add(
                egui::Button::new(RichText::new(label).size(design::SMALL).color(tint)).frame(true),
            );
            publish_button(ui.ctx(), &format!("acp-tool:{}", tool.id), btn.rect);
            if btn.clicked()
                && let Some((path, line)) = tool.locations.first()
            {
                *clicked_target = Some((path.clone(), *line, tool.has_diff));
            }
        }
        ChatEntry::Permission {
            request_id,
            title,
            options,
            chosen,
        } => draw_permission_card(
            ui,
            idx,
            *request_id,
            title,
            options,
            chosen.as_deref(),
            perm_choice,
        ),
        ChatEntry::Note(note_text) => {
            ui.label(
                RichText::new(note_text.as_str())
                    .size(design::SMALL)
                    .color(weak_col),
            );
        }
    }
}

fn draw_permission_card(
    ui: &mut Ui,
    idx: usize,
    request_id: u64,
    title: &str,
    options: &[PermissionOption],
    chosen: Option<&str>,
    perm_choice: &mut Option<(usize, u64, String, String)>,
) {
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, design::line_color(ui)))
        .inner_margin(design::PAD)
        .corner_radius(design::RADIUS)
        .show(ui, |ui| {
            ui.label(RichText::new(title).size(design::SMALL).strong());
            if let Some(done) = chosen {
                ui.label(RichText::new(format!("Chosen: {done}")).size(design::SMALL));
                return;
            }
            ui.horizontal_wrapped(|ui| {
                for opt in options {
                    let btn = ui.button(&opt.name);
                    publish_button(ui.ctx(), &format!("acp-perm:{}", opt.name), btn.rect);
                    if btn.clicked() {
                        *perm_choice =
                            Some((idx, request_id, opt.option_id.clone(), opt.name.clone()));
                    }
                }
            });
        });
}
