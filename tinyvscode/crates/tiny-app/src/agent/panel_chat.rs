//! `ACP` v1 conversation stream, permission cards, worktree slot tabs, and prompt composer inside
//! the Agent panel.

use std::sync::Arc;

use eframe::egui::{self, Color32, Key, RichText, ScrollArea, Stroke, TextEdit, Ui, Vec2};
use tiny_agent::acp::PermissionOption;
use tiny_git::MAX_SANDBOXES_PER_REPO;

use super::acp::{AcpPhase, ChatEntry};
use super::panel::outcome_mark;
use crate::app::App;
use crate::look::{design, icons};
use crate::markdown::view::fence_path;
use crate::shell::smoke::publish_button;

impl App {
    pub(crate) fn agent_chat_body(&mut self, ui: &mut Ui) {
        self.drain_worktree_acp_events();
        self.draw_slot_bar(ui);

        let active_slot = self.agent.acp.clamp_active_slot();
        let composer_h = design::COMPOSER_HEIGHT;
        let stream_h = (ui.available_height() - composer_h - 4.0).max(60.0);
        let languages = Arc::clone(&self.languages);
        let language_of = |tag: &str| languages.shared(&fence_path(tag));
        let colors = (self.theme.text, self.theme.weak_text, self.theme.added);

        let mut clicked_target: Option<(String, Option<u32>, bool)> = None;
        let mut perm_choice: Option<(usize, u64, String, String)> = None;

        ui.allocate_ui(Vec2::new(ui.available_width(), stream_h), |ui| {
            ScrollArea::vertical()
                .id_salt(("agent-acp-scroll", active_slot))
                .stick_to_bottom(true)
                .auto_shrink(false)
                .show(ui, |ui| {
                    design::padded(ui, |ui| {
                        let (entries, phase) = if active_slot == 0 {
                            (&mut self.agent.acp.entries, self.agent.acp.phase)
                        } else {
                            let wt = &mut self.agent.acp.worktree_slots[active_slot - 1];
                            (&mut wt.entries, wt.phase)
                        };
                        if entries.is_empty() {
                            let hint =
                                if matches!(phase, AcpPhase::Starting | AcpPhase::LoadingSaved) {
                                    "Starting ACP agent…"
                                } else if active_slot > 0 {
                                    "Ask this isolated worktree agent anything about its sandbox."
                                } else {
                                    "Ask the ACP coding agent anything about this workspace."
                                };
                            ui.label(RichText::new(hint).size(design::SMALL).color(colors.1));
                        }
                        for (idx, entry) in entries.iter_mut().enumerate() {
                            draw_chat_entry(
                                ui,
                                idx,
                                entry,
                                &language_of,
                                colors,
                                &mut clicked_target,
                                &mut perm_choice,
                            );
                            ui.add_space(design::UNIT * 1.5);
                        }
                    });
                });
        });

        if let Some((entry_idx, req_id, opt_id, opt_label)) = perm_choice {
            self.answer_active_acp_permission(entry_idx, req_id, &opt_id, opt_label);
        }
        if let Some((path, line, prefer_diff)) = clicked_target {
            if active_slot == 0 {
                self.open_agent_target(&path, line, prefer_diff);
            } else if let Some(slot) = self.agent.acp.worktree_slots.get(active_slot - 1) {
                let full = slot.sandbox.worktree_path.join(&path);
                self.open_file_at(&full, line, true);
            }
        }

        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.cursor().top(),
            Stroke::new(1.0, design::line_color(ui)),
        );
        self.draw_acp_composer(ui);
    }

    fn draw_slot_bar(&mut self, ui: &mut Ui) {
        let mut spawn_wt = false;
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
            if !self.restricted
                && self.agent.acp.worktree_slots.len() < MAX_SANDBOXES_PER_REPO
                && ui
                    .add(design::IconButton::new(
                        icons::NEW,
                        "New worktree agent: an isolated copy-on-write git worktree",
                    ))
                    .clicked()
            {
                spawn_wt = true;
            }
        });
        if let Some(slot_idx) = close_wt {
            self.close_worktree_acp_slot(slot_idx);
        }
        if spawn_wt && let Err(err) = self.spawn_worktree_acp_slot() {
            self.fail(err);
        }
    }

    fn draw_acp_composer(&mut self, ui: &mut Ui) {
        let active_slot = self.agent.acp.clamp_active_slot();
        let mut send_now = false;
        let mut cancel_now = false;
        design::padded(ui, |ui| {
            ui.add_space(design::UNIT);
            let focus_now = std::mem::take(&mut self.agent.acp.focus_input);
            let (draft, phase) = if active_slot == 0 {
                (&mut self.agent.acp.draft, self.agent.acp.phase)
            } else {
                let wt = &mut self.agent.acp.worktree_slots[active_slot - 1];
                (&mut wt.draft, wt.phase)
            };
            let edit = TextEdit::multiline(draft)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .hint_text("Ask agent… (Cmd/Ctrl+Enter to send)");
            // A long draft scrolls in its box, so Send and Stop stay in the panel.
            let resp = ScrollArea::vertical()
                .max_height(design::COMPOSER_TEXT_MAX)
                .stick_to_bottom(true)
                .show(ui, |ui| ui.add(edit))
                .inner;
            publish_button(ui.ctx(), "acp-input", resp.rect);
            if focus_now {
                resp.request_focus();
            }
            let cmd_enter =
                resp.has_focus() && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
            if cmd_enter {
                send_now = true;
            }
            ui.horizontal(|ui| {
                let busy = phase == AcpPhase::Busy;
                let can_send = !busy && !draft.trim().is_empty();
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
            let text = if active_slot == 0 {
                std::mem::take(&mut self.agent.acp.draft)
            } else {
                std::mem::take(&mut self.agent.acp.worktree_slots[active_slot - 1].draft)
            };
            self.send_acp_prompt(&text);
        }
        if cancel_now {
            self.cancel_active_acp();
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
