//! The top-right chat launcher discovers external headless CLIs independently of profiles.
use crate::app::App;
use crate::shell::smoke::publish_button;
use egui::{Popup, Ui};
use tiny_ui::{design, icons, providers};

impl App {
    pub(super) fn top_chat_icon_count(&self, width: f32) -> usize {
        let capacity = if width >= 960.0 {
            4
        } else if width >= 720.0 {
            2
        } else {
            0
        };
        self.agent
            .cli_chat
            .shown(&self.config.cli_chat.disabled)
            .iter()
            .filter(|(_, path)| path.is_some())
            .take(capacity)
            .count()
    }
    pub(super) fn top_chat_actions(&mut self, ui: &mut Ui, icon_count: usize) {
        let mut selected = None;
        let shown = self.agent.cli_chat.shown(&self.config.cli_chat.disabled);
        for (provider, _) in shown
            .iter()
            .filter(|(_, path)| path.is_some())
            .take(icon_count)
        {
            let label = format!("Open {}", provider.name());
            let glyph =
                providers::executable_icon(Some(provider.executable())).unwrap_or(icons::MORE);
            let button = ui.add(design::IconButton::new(glyph, &label));
            publish_button(ui.ctx(), &label, button.rect);
            if button.clicked() {
                selected = Some(*provider);
            }
        }
        let menu = ui.add(design::IconButton::new(
            icons::EXPANDED,
            "Choose chat provider",
        ));
        publish_button(ui.ctx(), "Choose chat provider", menu.rect);
        let chat = ui.add(design::IconButton::new("", "Open AI chat · Cmd+L"));
        design::chat_mark(
            ui,
            chat.rect.center(),
            design::ICON,
            ui.visuals().text_color(),
        );
        publish_button(ui.ctx(), "Open agent chat", chat.rect);
        if chat.clicked() {
            self.open_last_chat();
        }
        if menu.clicked() {
            self.agent.cli_chat.discover(ui.ctx());
        }
        Popup::menu(&menu).show(|ui| self.cli_provider_menu(ui));
        if let Some(provider) = selected {
            self.agent.cli_chat.open_provider(provider);
            self.open_cli_chat();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::smoke::button_rect;

    #[test]
    fn compact_bar_keeps_chat_and_provider_menu_and_wide_bar_exposes_discovered_cli() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        app.agent.cli_chat.available = [
            tiny_core::agent::cli::headless::Provider::Claude,
            tiny_core::agent::cli::headless::Provider::Codex,
            tiny_core::agent::cli::headless::Provider::Antigravity,
            tiny_core::agent::cli::headless::Provider::Cursor,
        ]
        .into_iter()
        .map(|p| (p, Some(std::path::PathBuf::from(p.executable()))))
        .collect();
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
                ["Claude", "Codex", "Google Antigravity", "Cursor"]
                    .into_iter()
                    .filter(|name| button_rect(&ctx, &format!("Open {name}")).is_some())
                    .count(),
                expected_cli
            );
            assert!(app.agent.acp.client.is_none());
        }
    }

    #[test]
    fn clicking_the_speech_bubble_reopens_the_last_chat_side_without_starting_acp() {
        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let ctx = tiny_ui::typeface::test_context();
        let frame = |app: &mut App, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.top_bar(ui),
            )
            .drop_without_applying_deltas();
        };
        let click = |app: &mut App| {
            frame(app, vec![]);
            let pos = button_rect(&ctx, "Open agent chat").unwrap().center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut app);
        assert!(app.agent.cli_chat.open && app.show_agent_panel);
        assert!(app.agent.acp.client.is_none());
        assert!(app.agent.cli_chat.sessions.iter().all(|s| !s.running()));

        // After a restart it reopens the side the user last chatted on.
        app.set_chat_mode(crate::agent::mode_switch::ChatMode::TinyAgent);
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        click(&mut app);
        assert!(!app.agent.cli_chat.open && app.show_agent_panel);
        assert!(app.agent.acp.client.is_none());
    }
}
