//! Moving a chat changes its presentation. The workspace owns its draft, turns and connection.
use crate::agent::{AgentTab, ChatEntry};
use crate::app::{Action, App, Tab, ui_state::RightPanelFocus};
use crate::look::{design, icons};
use egui::{Align, Layout, Ui};
use tiny_agent::acp::SessionSummary;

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
            self.open_tab(Tab::Chat);
        }
        if self.agent.tab == AgentTab::Chat {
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
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let dock = ui.add(design::IconButton::new(icons::FORWARD, DOCK_CHAT));
            dock.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, DOCK_CHAT));
            crate::shell::smoke::publish_button(ui.ctx(), DOCK_CHAT, dock.rect);
            if dock.clicked() {
                self.actions.push(Action::MoveChatToPanel);
            }
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), design::ROW),
                Layout::left_to_right(Align::Center).with_main_wrap(true),
                |ui| {
                    ui.spacing_mut().item_spacing.x = design::UNIT;
                    self.agent_panel_toolbar_buttons(ui, AgentTab::Chat, width);
                },
            );
        });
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
                id: "one".into(),
                title: "Another conversation".into(),
                updated_at: None,
            },
            SessionSummary {
                id: "two".into(),
                title: "Finished design review".into(),
                updated_at: None,
            },
            SessionSummary {
                id: "opaque-id".into(),
                title: "opaque-id".into(),
                updated_at: None,
            },
            SessionSummary {
                id: "new".into(),
                title: "New chat".into(),
                updated_at: None,
            },
        ];
        let entries = [
            ChatEntry::Note("Connection note".into()),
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
