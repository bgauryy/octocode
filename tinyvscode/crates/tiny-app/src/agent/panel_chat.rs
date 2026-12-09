//! `ACP` v1 conversation stream, permission cards, worktree slot tabs, and prompt composer inside
//! the Agent panel.

use std::sync::Arc;

use eframe::egui::{self, ScrollArea, Ui};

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
        self.pending_permissions(ui);
        if self.session_navigation(ui) {
            return;
        }
        self.draw_slot_bar(ui);

        let active_slot = self.agent.acp.clamp_active_slot();
        let bounds = ui.available_rect_before_wrap();
        let scroll_id = self.chat_scroll_id(ui, active_slot);
        let (transcript, composer) =
            chat_regions(bounds, self.chat_footer_height(ui, active_slot, scroll_id));
        let languages = Arc::clone(&self.languages);
        let language_of = |tag: &str| languages.shared(&fence_path(tag));
        let colors = (self.theme.text, self.theme.weak_text, self.theme.added);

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
        super::transcript::scroll::show(&mut reader, scroll_id, |ui| {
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
                colors,
                &mut content,
                &mut clicked_target,
            );
        });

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

fn chat_regions(bounds: egui::Rect, composer_height: f32) -> (egui::Rect, egui::Rect) {
    let edge = if bounds.width() < 400.0 { 8.0 } else { 16.0 };
    let width = (bounds.width() - 2.0 * edge).clamp(0.0, CHAT_MEASURE);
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
            let (stream, composer) = chat_regions(bounds, 62.0);
            assert!(bounds.contains_rect(composer) && bounds.contains_rect(stream));
            assert!(stream.bottom() <= composer.top());
            assert_eq!(stream.x_range(), composer.x_range());
            assert!((bounds.bottom() - composer.bottom() - 8.0).abs() < f32::EPSILON);
            assert!(composer.width() <= CHAT_MEASURE);
        }
    }
}

#[cfg(test)]
mod compact_tests {
    use super::*;
    use crate::shell::smoke::button_rect;
    use tiny_core::agent::acp::ModelOptions;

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
        app.config.agent.default_profile = Some("bound".into());
        for (kind, direct) in [
            (tiny_core::config::AgentKind::Api, true),
            (tiny_core::config::AgentKind::Acp, false),
            (tiny_core::config::AgentKind::Terminal, false),
            (tiny_core::config::AgentKind::Codex, false),
        ] {
            app.config.agent.profiles.insert(
                "bound".into(),
                tiny_core::config::AgentProfile {
                    kind,
                    models: vec!["long".into()],
                    ..Default::default()
                },
            );
            for session in [None, Some("restored")] {
                app.agent.acp.session_id = session.map(str::to_owned);
                let ctx = tiny_ui::typeface::test_context();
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
                let model = button_rect(&ctx, "Session model");
                assert_eq!(model.is_some(), direct);
                let Some(model) = model else { continue };
                assert!(bounds.contains_rect(send), "{send:?}");
                assert!(bounds.contains_rect(model), "{model:?}");
                assert!(model.right() <= send.left(), "{model:?} overlaps {send:?}");
            }
        }
    }
}
