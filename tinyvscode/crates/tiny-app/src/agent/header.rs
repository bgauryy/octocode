//! The left of the chat header holds the profile and model. The right holds New Chat, Chat
//! history and the menu for worktrees, connection and settings.
use eframe::egui::{self, Ui};

use super::acp::AgentTab;
use crate::app::{Action, App};
use crate::shell::smoke::publish_button;
use tiny_ui::design::{self, toolbar};
use tiny_ui::icons;

/// The room the right-hand buttons take: three targets and their gaps.
const BUTTONS: f32 = 3.0 * (toolbar::TARGET + toolbar::GAP);

impl App {
    pub(crate) fn agent_panel_toolbar_buttons(&mut self, ui: &mut Ui, tab: AgentTab, width: f32) {
        let slot = self.agent.acp.clamp_active_slot();
        let phase = self.agent.acp.slot_mut(slot).map(|state| *state.phase);
        let auth = match phase {
            Some(crate::agent::AcpPhase::NeedsAuthentication) => "Sign in",
            Some(crate::agent::AcpPhase::Authenticating) => "Signing in…",
            _ => "",
        };
        let reserved = if tab != AgentTab::Chat {
            toolbar::TARGET + toolbar::GAP
        } else if auth.is_empty() {
            BUTTONS
        } else {
            2.0 * (toolbar::TARGET + toolbar::GAP) + toolbar::label_width(ui, auth) + toolbar::GAP
        };
        let room = (ui.available_width() - reserved - toolbar::GAP).max(toolbar::TARGET);
        ui.allocate_ui_with_layout(
            egui::vec2(room, toolbar::TARGET),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                self.profile_controls(ui, tab, slot, room);
            },
        );
        toolbar::remaining(ui, |ui| {
            self.overflow(ui, tab, slot);
            if tab == AgentTab::Chat {
                let history = toolbar::control(
                    ui,
                    icons::FILES,
                    "Chat history",
                    self.sessions_open(width),
                    toolbar::TARGET,
                );
                publish_button(ui.ctx(), "Chat history", history.rect);
                if history.clicked() {
                    self.toggle_sessions(width);
                }
            }
            // While the agent asks to be signed in, its sign-in takes the place of new chats.
            if tab != AgentTab::Chat || self.authentication_controls(ui, slot) {
                return;
            }
            let enabled = self.new_chat_enabled();
            // A greyed New Chat says why: nothing is connected, or a reply is still coming.
            let why = if self.chat_connected(slot) {
                "New Chat · after the reply finishes"
            } else {
                "New Chat · connect an agent first"
            };
            let new = ui
                .add_enabled_ui(enabled, |ui| toolbar::icon(ui, icons::NEW, "New Chat"))
                .inner;
            let new = if enabled {
                new
            } else {
                new.on_disabled_hover_text(why)
            };
            publish_button(ui.ctx(), "New Chat", new.rect);
            if new.clicked() {
                self.start_new_acp_session();
            }
        });
    }

    fn profile_controls(&mut self, ui: &mut Ui, tab: AgentTab, slot: usize, room: f32) {
        self.profile_picker(ui, (room * 0.5).max(toolbar::TARGET));
        if tab == AgentTab::Chat {
            let available = ui.available_width().max(toolbar::TARGET);
            ui.allocate_ui_with_layout(
                egui::vec2(available, toolbar::TARGET),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    self.session_model_control(ui, slot);
                },
            );
        } else if !self.agent.activity.is_empty()
            && toolbar::icon(ui, icons::DISCARD, "Clear activity").clicked()
        {
            self.agent.activity.clear();
        }
    }

    fn overflow(&mut self, ui: &mut Ui, tab: AgentTab, slot: usize) {
        let more = toolbar::icon(ui, icons::MORE, "Chat actions");
        publish_button(ui.ctx(), "Chat actions", more.rect);
        let mut chosen = None;
        egui::Popup::menu(&more).show(|ui| {
            if tab == AgentTab::Chat {
                if self.can_new_worktree_chat() {
                    let worktree = ui.add(design::menu_entry(
                        "New worktree chat",
                        String::new(),
                        false,
                    ));
                    publish_button(ui.ctx(), "New worktree chat", worktree.rect);
                    if worktree.clicked() {
                        chosen = Some(Choice::Worktree);
                        ui.close();
                    }
                }
                if !self.chat_connected(slot) {
                    let connect = ui.add_enabled(
                        !self.restricted,
                        design::menu_entry("Connect", String::new(), false),
                    );
                    publish_button(ui.ctx(), "Connect chat", connect.rect);
                    if connect.clicked() {
                        chosen = Some(Choice::Connect);
                    }
                }
                design::menu_separator(ui);
            }
            let settings = ui.add(design::menu_entry("Agent Settings", String::new(), false));
            publish_button(ui.ctx(), "Agent settings", settings.rect);
            if settings.clicked() {
                chosen = Some(Choice::Settings);
            }
        });
        match chosen {
            Some(Choice::Worktree) => self.new_worktree_chat(),
            Some(Choice::Connect) => self.connect_chat(slot),
            Some(Choice::Settings) => self.actions.push(
                self.current_profile_name()
                    .map(str::to_owned)
                    .map_or(Action::OpenSettings, Action::ProfileSettings),
            ),
            None => {}
        }
    }
}

/// What the ⋯ menu was asked for.
enum Choice {
    Worktree,
    Connect,
    Settings,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AcpPhase;

    #[test]
    fn long_provider_and_model_leave_room_for_navigation_at_dock_width() {
        let home = crate::agent::tests::tmp_dir();
        let root = crate::agent::tests::tmp_dir();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let name = "Team provider with a very long name";
        app.config.agent.default_profile = Some(name.into());
        app.config.agent.profiles.insert(
            name.into(),
            tiny_core::config::AgentProfile {
                kind: tiny_core::config::AgentKind::Api,
                default_model: Some("claude-with-a-long-model-name".into()),
                ..Default::default()
            },
        );
        let ctx = tiny_ui::typeface::test_context();
        for width in [220.0, 320.0, 480.0] {
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 100.0));
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    toolbar::row(ui, |ui| {
                        app.agent_panel_toolbar_buttons(ui, AgentTab::Chat, width);
                    });
                },
            )
            .drop_without_applying_deltas();
            let rect = |name| crate::shell::smoke::button_rect(&ctx, name).expect(name);
            let actions = [rect("New Chat"), rect("Chat history"), rect("Chat actions")];
            for target in actions {
                assert!(bounds.contains_rect(target), "{width}: {target:?}");
            }
            assert!(rect("Chat profile").right() <= actions[0].left());
            assert!(rect("Session model").right() <= actions[0].left());
        }
    }

    /// An agent that asks to be signed in gets its Sign in where the new-chat buttons stand;
    /// without that ask the buttons are back.
    #[test]
    fn a_chat_that_needs_sign_in_shows_the_sign_in_control() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let ctx = app.ctx.clone();
        let frame = |app: &mut App| {
            let mut texts = Vec::new();
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                toolbar::row(ui, |ui| {
                    app.agent_panel_toolbar_buttons(ui, AgentTab::Chat, 320.0);
                });
            });
            for shape in &output.shapes {
                if let egui::Shape::Text(text) = &shape.shape {
                    texts.push(text.galley.text().to_owned());
                }
            }
            output.drop_without_applying_deltas();
            texts
        };
        app.agent.acp.phase = AcpPhase::NeedsAuthentication;
        assert!(frame(&mut app).iter().any(|text| text.contains("Sign in")));
        app.agent.acp.phase = AcpPhase::Idle;
        let texts = frame(&mut app);
        assert!(!texts.iter().any(|text| text.contains("Sign in")));
        assert!(texts.iter().any(|text| text == icons::NEW));
    }
}
