//! `ACP` v1 conversation stream, permission cards, worktree slot tabs, and prompt composer inside
//! the Agent panel.

use std::sync::Arc;

use eframe::egui::{self, ScrollArea, Ui};

use super::acp::AcpPhase;
use super::transcript::draw_chat_entry;
use crate::app::App;
use crate::look::{design, icons};
use crate::markdown::view::fence_path;
use crate::shell::smoke::publish_button;

impl App {
    pub(crate) fn agent_chat_body(&mut self, ui: &mut Ui) {
        self.drain_worktree_acp_events();
        if self.restricted && ui.button("Review workspace trust in Settings").clicked() {
            self.actions.push(crate::app::Action::OpenSettings);
        }
        self.pending_permissions(ui);
        if self.session_navigation(ui) {
            return;
        }
        if !self.agent.acp.worktree_slots.is_empty() {
            self.draw_slot_bar(ui);
        }

        let active_slot = self.agent.acp.clamp_active_slot();
        let bounds = ui.available_rect_before_wrap();
        let (transcript, composer) = chat_regions(bounds, super::composer::HEIGHT);
        let scroll_id = self.chat_scroll_id(ui, active_slot);
        let languages = Arc::clone(&self.languages);
        let language_of = |tag: &str| languages.shared(&fence_path(tag));
        let colors = (self.theme.text, self.theme.weak_text, self.theme.added);

        let mut clicked_target: Option<(String, Option<u32>, bool)> = None;

        let show_starters = self.agent.acp.slot_mut(active_slot).is_some_and(|s| {
            *s.phase == AcpPhase::Idle && s.entries.is_empty() && s.draft.is_empty()
        }) && !self.restricted
            && !self.workspace_spec.is_empty();
        let suggested = (show_starters && active_slot == 0)
            .then(|| self.suggested_chat_file())
            .flatten();
        let mut starter = None;
        let mut reader = ui.new_child(egui::UiBuilder::new().max_rect(transcript));
        reader.shrink_clip_rect(transcript);
        ScrollArea::vertical()
            .id_salt(scroll_id)
            .stick_to_bottom(true)
            .auto_shrink(false)
            .show(&mut reader, |ui| {
                let (entries, phase) = if active_slot == 0 {
                    (&mut self.agent.acp.entries, self.agent.acp.phase)
                } else {
                    let wt = &mut self.agent.acp.worktree_slots[active_slot - 1];
                    (&mut wt.entries, wt.phase)
                };
                if show_starters {
                    starter = super::empty_chat::show(ui, suggested.as_deref());
                }
                if entries.is_empty() {
                    match phase {
                        AcpPhase::Starting => {
                            ui.weak("Connecting to agent…");
                        }
                        AcpPhase::LoadingSaved => {
                            ui.weak("Opening conversation…");
                        }
                        _ => {}
                    }
                }
                for (idx, entry) in entries.iter_mut().enumerate() {
                    draw_chat_entry(ui, idx, entry, &language_of, colors, &mut clicked_target);
                    ui.add_space(design::UNIT * 3.0);
                }
                if phase == AcpPhase::Busy {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(design::TEXT));
                        ui.weak("Working…");
                    });
                }
            });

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
        self.draw_acp_composer(&mut footer);
        ui.advance_cursor_after_rect(bounds);
    }

    fn pending_permissions(&mut self, ui: &mut Ui) {
        let slot = self.agent.acp.clamp_active_slot();
        let Some(state) = self.agent.acp.slot_mut(slot) else {
            return;
        };
        if state.pending.is_empty() {
            return;
        }
        let mut choice = None;
        ScrollArea::vertical()
            .id_salt(("pending-permissions", slot))
            .max_height(ui.available_height() * 0.45)
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                for request in state.pending.iter() {
                    ui.push_id(request.request_id, |ui| {
                        super::transcript::draw_permission_card(
                            ui,
                            request.request_id,
                            &request.title,
                            &request.options,
                            &mut choice,
                        );
                    });
                }
            });
        if let Some((id, option)) = choice {
            self.answer_active_acp_permission(id, &option);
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

fn chat_regions(bounds: egui::Rect, composer_height: f32) -> (egui::Rect, egui::Rect) {
    let edge = if bounds.width() < 400.0 { 8.0 } else { 16.0 };
    let width = (bounds.width() - 2.0 * edge).clamp(0.0, 800.0);
    let left = bounds.center().x - width / 2.0;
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
mod tests {
    use super::*;

    #[test]
    fn composer_stays_inside_the_dock_and_aligns_with_the_transcript() {
        for (width, height) in [(220.0, 55.0), (300.0, 500.0), (1250.0, 800.0)] {
            let bounds =
                egui::Rect::from_min_size(egui::pos2(77.0, 30.0), egui::vec2(width, height));
            let (stream, composer) = chat_regions(bounds, super::super::composer::HEIGHT);
            assert!(bounds.contains_rect(composer) && bounds.contains_rect(stream));
            assert!(stream.bottom() <= composer.top());
            assert_eq!(stream.x_range(), composer.x_range());
            assert!((bounds.bottom() - composer.bottom() - 8.0).abs() < f32::EPSILON);
            assert!(composer.width() <= 800.0);
        }
    }
}

#[cfg(test)]
mod compact_tests {
    use super::*;
    use crate::shell::smoke::button_rect;
    use tiny_agent::acp::ModelOptions;

    #[test]
    fn short_composer_fits_send_and_the_selected_model() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.acp.models = Some(ModelOptions {
            config_id: "model".into(),
            current: "long".into(),
            choices: vec![("long".into(), "Long model name ".repeat(32))],
        });
        let ctx = crate::look::typeface::test_context();
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(120.0, 55.0));
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            },
            |ui| {
                app.agent_chat_body(ui);
            },
        )
        .textures_delta
        .clear();
        let send = button_rect(&ctx, "Send").unwrap();
        let model = button_rect(&ctx, "Session model").unwrap();
        assert!(bounds.contains_rect(send), "{send:?}");
        assert!(bounds.contains_rect(model), "{model:?}");
        assert!(model.right() <= send.left(), "{model:?} overlaps {send:?}");
    }
}
