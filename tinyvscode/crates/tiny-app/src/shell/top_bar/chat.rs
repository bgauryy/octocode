//! Chat launchers share the personal profile registry with the composer and Settings.
use crate::agent::provider_icons;
use crate::app::{Action, App};
use crate::shell::smoke::publish_button;
use egui::{Popup, Ui};
use tiny_core::config::AgentKind;
use tiny_ui::{design, icons};

impl App {
    pub(super) fn top_chat_icon_count(&self, width: f32) -> usize {
        let capacity = if width >= 960.0 {
            4
        } else if width >= 720.0 {
            2
        } else {
            0
        };
        self.config
            .agent
            .profiles
            .values()
            .filter(|p| provider_icons::profile_icon(p).is_some())
            .take(capacity)
            .count()
    }

    pub(super) fn top_chat_actions(&mut self, ui: &mut Ui, icon_count: usize) {
        let mut selected = None;
        for (name, icon) in self
            .config
            .agent
            .profiles
            .iter()
            .filter_map(|(name, profile)| {
                provider_icons::profile_icon(profile).map(|icon| (name, icon))
            })
            .take(icon_count)
        {
            let label = format!("Open {name}");
            let button = ui.add(design::IconButton::new(icon, &label));
            publish_button(ui.ctx(), &label, button.rect);
            if button.clicked() {
                selected = Some(name.clone());
            }
        }
        let menu = ui.add(design::IconButton::new(
            icons::EXPANDED,
            "Choose chat provider",
        ));
        publish_button(ui.ctx(), "Choose chat provider", menu.rect);
        let chat = ui.add(design::IconButton::new("", "Open agent chat"));
        design::chat_mark(
            ui,
            chat.rect.center(),
            design::ICON,
            ui.visuals().text_color(),
        );
        publish_button(ui.ctx(), "Open agent chat", chat.rect);
        let open = chat.clicked();
        if open && !self.structured_profile_selected() && !self.config.agent.profiles.is_empty() {
            Popup::open_id(ui.ctx(), Popup::default_response_id(&menu));
        } else if open {
            if self.restricted
                || self.workspace_spec.is_empty()
                || !self.structured_profile_selected()
            {
                self.place_chat_in_editor();
            } else {
                self.open_agent();
            }
        }
        Popup::menu(&menu).show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(ui.ctx().content_rect().height() * 0.6)
                .show(ui, |ui| {
                    for (name, profile) in &self.config.agent.profiles {
                        let title = provider_icons::profile_label(name, Some(profile));
                        let row = ui.selectable_label(
                            self.current_profile_name() == Some(name),
                            title.as_ref(),
                        );
                        if row
                            .on_hover_text(match profile.kind {
                                AgentKind::Api => "Tiny Agent · API provider",
                                AgentKind::Terminal => "Open CLI in terminal",
                                AgentKind::Codex | AgentKind::Acp => "Open structured agent chat",
                            })
                            .clicked()
                        {
                            selected = Some(name.clone());
                            ui.close();
                        }
                    }
                    if !self.config.agent.profiles.is_empty() {
                        ui.separator();
                    }
                    if ui.button("Configure providers…").clicked() {
                        self.actions.push(Action::OpenSettings);
                        ui.close();
                    }
                });
        });
        if let Some(name) = selected {
            if self.dock_profile() == Some(name.as_str()) {
                self.with_dock_chat(|app| {
                    app.agent.acp.focus_input = true;
                    app.connect_chat_in_place();
                });
                self.show_agent_panel = true;
                self.agent.tab = crate::agent::AgentTab::Chat;
                self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;
            } else {
                self.select_agent_profile(name);
                self.open_agent();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::smoke::button_rect;
    use tiny_core::config::AgentProfile;

    #[test]
    fn compact_bar_keeps_chat_and_provider_menu_and_wide_bar_exposes_configured_cli() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        for (name, cmd) in [
            ("Claude", "claude"),
            ("Codex", "codex"),
            ("Gemini", "gemini"),
            ("Cursor", "agent"),
        ] {
            app.config.agent.profiles.insert(
                name.into(),
                AgentProfile {
                    program: Some(cmd.into()),
                    ..AgentProfile::default()
                },
            );
        }
        for (width, expected_cli) in [(640.0, 0), (800.0, 2), (1440.0, 4)] {
            let ctx = tiny_ui::typeface::test_context();
            let bounds = egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, super::super::TOP_BAR_HEIGHT),
            );
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| app.top_bar(ui),
            )
            .textures_delta
            .clear();
            let chat = button_rect(&ctx, "Open agent chat").unwrap();
            let menu = button_rect(&ctx, "Choose chat provider").unwrap();
            assert!(bounds.contains_rect(chat) && bounds.contains_rect(menu));
            assert!(chat.right() <= menu.left());
            assert_eq!(
                ["Claude", "Codex", "Gemini", "Cursor"]
                    .into_iter()
                    .filter(|name| button_rect(&ctx, &format!("Open {name}")).is_some())
                    .count(),
                expected_cli
            );
            assert!(app.agent.acp.client.is_none());
        }
    }
}
