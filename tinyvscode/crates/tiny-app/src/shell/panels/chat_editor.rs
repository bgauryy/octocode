//! Moving a chat changes its presentation. The workspace owns its draft, turns and connection.
use crate::agent::{AgentTab, ChatEntry};
use crate::app::{Action, App, Tab, ui_state::RightPanelFocus};
use egui::{Align, Layout, Ui};
use tiny_core::agent::acp::SessionSummary;
use tiny_ui::{design, icons};

const DOCK_CHAT: &str = "Move to Right Panel";
const NEW_CHAT: &str = "New Chat";

impl App {
    pub(crate) fn chat_editor_index(&self) -> Option<usize> {
        self.tabs.iter().position(|tab| matches!(tab, Tab::Chat))
    }

    pub(crate) fn place_chat_in_editor(&mut self) {
        if let Some(index) = self.chat_editor_index() {
            self.active_tab = index;
            self.ui_state.record_active(index, self.tabs.len());
        } else {
            self.clear_dock_profile();
            self.open_tab(Tab::Chat);
        }
        if self.agent.tab == AgentTab::Chat && self.dock_profile().is_none() {
            self.show_agent_panel = false;
        }
        self.agent.acp.focus_input = true;
    }

    pub(crate) fn focus_structured_chat(&mut self) {
        if self.chat_editor_index().is_some() {
            self.place_chat_in_editor();
        } else {
            self.place_chat_in_panel();
        }
    }

    pub(crate) fn place_chat_in_panel(&mut self) {
        if let Some(index) = self.chat_editor_index() {
            self.close_tab(index);
        }
        self.agent.tab = AgentTab::Chat;
        self.show_agent_panel = true;
        self.ui_state.right_panel_focus = RightPanelFocus::Agent;
        self.agent.acp.focus_input = true;
    }

    pub(super) fn chat_editor_title(&self, limit: usize) -> String {
        let chat = &self.agent.acp;
        let active_worktree = chat
            .active_slot
            .checked_sub(1)
            .and_then(|index| chat.worktree_slots.get(index));
        let (current, sessions, entries) = match active_worktree {
            Some(slot) => (&slot.session_id, &slot.sessions, &slot.entries),
            _ => (&chat.session_id, &chat.sessions, &chat.entries),
        };
        conversation_title(current.as_deref(), sessions, entries, limit)
    }

    pub(super) fn chat_editor(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        // A split editor can be narrower than its dock. Give placement actions their own row there.
        if width < 10.0 * design::toolbar::TARGET {
            design::toolbar::row(ui, |ui| {
                self.agent_panel_toolbar_buttons(ui, AgentTab::Chat, width);
            });
            design::toolbar::row(ui, |ui| {
                design::toolbar::remaining(ui, |ui| self.chat_placement_actions(ui));
            });
        } else {
            design::toolbar::row(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.chat_placement_actions(ui);
                    ui.allocate_ui_with_layout(
                        ui.available_size(),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            self.agent_panel_toolbar_buttons(ui, AgentTab::Chat, width);
                        },
                    );
                });
            });
        }
        ui.separator();
        if self.structured_profile_selected() || self.agent.acp.client.is_some() {
            self.agent_chat_body(ui);
        } else {
            ui.label("Select a structured agent in Settings to use native chat.");
            if ui.button("Choose agent").clicked() {
                self.actions.push(Action::OpenSettings);
            }
        }
    }
    fn chat_placement_actions(&mut self, ui: &mut Ui) {
        let dock = design::toolbar::icon(ui, icons::FORWARD, DOCK_CHAT);
        crate::shell::smoke::publish_button(ui.ctx(), DOCK_CHAT, dock.rect);
        if dock.clicked() {
            self.actions.push(Action::MoveChatToPanel);
        }
        self.split_chat_menu(ui);
    }

    fn split_chat_menu(&mut self, ui: &mut Ui) {
        let profiles: Vec<_> = self
            .config
            .agent
            .profiles
            .iter()
            .filter(|(_, profile)| profile.kind != tiny_core::config::AgentKind::Terminal)
            .map(|(id, _)| id.clone())
            .collect();
        if profiles.is_empty() {
            return;
        }
        let response = design::toolbar::icon(ui, icons::FILES, "Open another chat in Right Panel");
        crate::shell::smoke::publish_button(
            ui.ctx(),
            "Open another chat in Right Panel",
            response.rect,
        );
        egui::Popup::menu(&response).show(|ui| {
            ui.weak("Chat in Right Panel");
            for id in profiles {
                let item = ui.selectable_label(self.dock_profile() == Some(&id), &id);
                crate::shell::smoke::publish_button(
                    ui.ctx(),
                    &format!("Dock chat: {id}"),
                    item.rect,
                );
                if item.clicked() {
                    self.split_chat(&id);
                    ui.close();
                }
            }
        });
    }
}

fn conversation_title(
    current: Option<&str>,
    sessions: &[SessionSummary],
    entries: &[ChatEntry],
    limit: usize,
) -> String {
    let named = current
        .and_then(|id| sessions.iter().find(|session| session.id == id))
        .filter(|session| session.title.trim() != session.id)
        .map(|session| short_title(&session.title, limit))
        .filter(|title| {
            !title.is_empty()
                && ![NEW_CHAT, "Agent Chat", "Untitled"]
                    .iter()
                    .any(|fallback| title.eq_ignore_ascii_case(fallback))
        });
    named
        .or_else(|| {
            entries.iter().find_map(|entry| {
                let ChatEntry::User(text) = entry else {
                    return None;
                };
                let title = short_title(text, limit);
                (!title.is_empty()).then_some(title)
            })
        })
        .unwrap_or_else(|| NEW_CHAT.to_owned())
}

fn short_title(text: &str, limit: usize) -> String {
    let mut title = String::new();
    let mut remaining = limit;
    let mut space = false;
    for character in text.chars() {
        if matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            continue;
        }
        if character.is_whitespace() || character.is_control() {
            space = !title.is_empty();
            continue;
        }
        if remaining <= usize::from(space) {
            if remaining == 0 {
                title.pop();
            }
            title.push('…');
            break;
        }
        if space {
            title.push(' ');
            remaining -= 1;
            space = false;
        }
        title.push(character);
        remaining -= 1;
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_actions_stay_on_one_centerline_at_every_supported_width() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let name = "A deliberately long provider profile for this workspace";
        app.config
            .agent
            .profiles
            .insert(name.into(), tiny_core::config::AgentProfile::default());
        app.config.agent.default_profile = Some(name.into());
        let ctx = app.ctx.clone();
        for width in [
            *design::PLUGIN_PANEL_WIDTH_RANGE.start(),
            250.0,
            320.0,
            640.0,
        ] {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_width(width);
                let left = ui.cursor().left();
                design::toolbar::row(ui, |ui| {
                    app.agent_panel_toolbar_buttons(ui, AgentTab::Chat, width);
                });
                // Profile at the left, then the three persistent navigation controls.
                let boxes = ["Chat profile", "New Chat", "Chat history", "Chat actions"]
                    .map(|name| crate::shell::smoke::button_rect(ui.ctx(), name).expect(name));
                assert!(boxes[0].left() >= left + f32::from(design::PAD));
                for pair in boxes.windows(2) {
                    assert!(
                        pair[0].right() + design::toolbar::GAP <= pair[1].left() + 0.1,
                        "width {width}: {boxes:?}"
                    );
                    assert!(
                        (pair[0].center().y - pair[1].center().y).abs() < 0.1,
                        "width {width}: {boxes:?}"
                    );
                }
                assert!((boxes[3].right() - (left + width - f32::from(design::PAD))).abs() < 0.1);
            });
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn moving_chat_preserves_the_shared_draft_and_single_editor() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.acp.draft = "unfinished question".into();
        assert_eq!(app.chat_editor_title(48), "New Chat");
        app.agent
            .acp
            .entries
            .push(ChatEntry::User("First question".into()));
        app.agent.tab = AgentTab::Chat;
        app.show_agent_panel = true;
        app.place_chat_in_editor();
        app.place_chat_in_editor();
        assert!(matches!(&app.tabs[..], [Tab::Chat]));
        assert_eq!(app.chat_editor_title(48), "First question");
        assert!(!app.show_agent_panel);
        app.place_chat_in_panel();
        assert!(app.tabs.is_empty());
        assert!(app.show_agent_panel);
        assert_eq!(app.agent.acp.draft, "unfinished question");
        assert!(app.agent.acp.client.is_none());
    }

    #[test]
    fn title_prefers_the_selected_session_and_only_falls_back_to_sent_prompts() {
        let sessions = [
            SessionSummary {
                plan_progress: None,
                id: "one".into(),
                title: "Another conversation".into(),
                updated_at: None,
                updated_at_unix: None,
            },
            SessionSummary {
                plan_progress: None,
                id: "two".into(),
                title: "Finished design review".into(),
                updated_at: None,
                updated_at_unix: None,
            },
            SessionSummary {
                plan_progress: None,
                id: "opaque-id".into(),
                title: "opaque-id".into(),
                updated_at: None,
                updated_at_unix: None,
            },
            SessionSummary {
                plan_progress: None,
                id: "new".into(),
                title: "New chat".into(),
                updated_at: None,
                updated_at_unix: None,
            },
        ];
        let entries = [
            ChatEntry::note(crate::agent::NoteKind::Info, "Connection note"),
            ChatEntry::User("  ".into()),
            ChatEntry::User("First\n  prompt".into()),
            ChatEntry::User("Second prompt".into()),
        ];
        assert_eq!(
            conversation_title(Some("two"), &sessions, &entries, 48),
            "Finished design review"
        );
        for id in ["unknown", "opaque-id", "new"] {
            assert_eq!(
                conversation_title(Some(id), &sessions, &entries, 48),
                "First prompt"
            );
        }
        assert_eq!(conversation_title(None, &sessions, &[], 48), "New Chat");
    }

    #[test]
    fn title_truncation_keeps_unicode_and_flattens_controls() {
        assert_eq!(short_title("猫🚀冬夏", 3), "猫🚀…");
        assert_eq!(short_title("猫🚀冬 \n ", 3), "猫🚀冬");
        assert_eq!(
            short_title("  Ask\r\n\t about\u{202e} code ", 48),
            "Ask about code"
        );
    }
}
