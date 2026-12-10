//! A second chat borrows its own parked connection while the dock draws or handles an event.
use super::{App, profile_key};
use crate::agent::AgentTab;
use crate::app::ui_state::RightPanelFocus;
use tiny_core::config::AgentKind;

pub(super) struct DockBinding {
    pub(super) name: String,
    pub(super) key: String,
}

impl App {
    pub(crate) fn profile_picker(&mut self, ui: &mut egui::Ui, limit: f32) {
        if self.config.agent.profiles.is_empty() {
            return;
        }
        let label = self
            .current_profile_name()
            .unwrap_or("Default agent")
            .to_owned();
        let title = crate::agent::provider_icons::profile_label(
            &label,
            self.config.agent.profiles.get(&label),
        );
        if self.in_split_dock() {
            let galley = tiny_ui::design::label_galley(
                ui,
                &title,
                tiny_ui::design::TEXT,
                ui.visuals().text_color(),
                limit - 8.0,
            );
            let (rect, response) = ui.allocate_exact_size(
                egui::vec2(galley.size().x + 8.0, tiny_ui::design::toolbar::TARGET),
                egui::Sense::hover(),
            );
            tiny_ui::design::paint_centered(ui, rect.center(), galley, ui.visuals().text_color());
            response.on_hover_text(&label);
            return;
        }
        let trigger = tiny_ui::design::toolbar::control(
            ui,
            &format!("{title} {}", tiny_ui::icons::EXPANDED),
            &format!("Chat profile · {label}"),
            false,
            limit,
        );
        crate::shell::smoke::publish_button(ui.ctx(), "Chat profile", trigger.rect);
        let mut selected = None;
        egui::Popup::menu(&trigger).show(|ui| {
            let groups = super::picker::picker_groups(&self.config.agent.profiles);
            // One group (only `config.toml`'s profiles, or one provider) needs no heading.
            let headed = groups.len() > 1;
            for group in groups {
                if headed {
                    super::picker::heading(ui, &group);
                }
                for name in group.profiles {
                    let profile = self.config.agent.profiles.get(name);
                    let mut text =
                        crate::agent::provider_icons::profile_label(name, profile).into_owned();
                    // A profile left running says what it is doing, so it can be found again.
                    if let Some(status) = self.profile_status(name) {
                        text = format!("{text} · {status}");
                    }
                    let item = ui.selectable_label(name == label, text);
                    crate::shell::smoke::publish_button(
                        ui.ctx(),
                        &format!("profile:{name}"),
                        item.rect,
                    );
                    if item.clicked() {
                        selected = Some(name.to_owned());
                        ui.close();
                    }
                }
            }
        });
        if let Some(id) = selected {
            self.select_agent_profile(id);
            self.agent.tab = if self.structured_profile_selected() {
                AgentTab::Chat
            } else {
                AgentTab::Activity
            };
        }
    }

    pub(crate) fn dock_profile(&self) -> Option<&str> {
        self.agent
            .connections
            .dock
            .as_ref()
            .map(|dock| dock.name.as_str())
    }

    pub(crate) fn clear_dock_profile(&mut self) {
        self.agent.connections.dock = None;
    }

    pub(crate) fn split_chat(&mut self, name: &str) {
        if self.chat_editor_index().is_none()
            || !self
                .config
                .agent
                .profiles
                .get(name)
                .is_some_and(|profile| profile.kind != AgentKind::Terminal)
        {
            return;
        }
        self.sync_agent_profile();
        let Some(key) = profile_key(&self.config, Some(name)) else {
            return;
        };
        self.agent
            .connections
            .docked
            .entry(key.clone())
            .or_default()
            .focus_input = true;
        self.agent.connections.dock = Some(DockBinding {
            name: name.to_owned(),
            key,
        });
        self.agent.tab = AgentTab::Chat;
        self.show_agent_panel = true;
        self.ui_state.right_panel_focus = RightPanelFocus::Agent;
    }

    pub(crate) fn with_dock_chat<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        let Some(dock) = self.agent.connections.dock.take() else {
            return draw(self);
        };
        let result = self.with_docked(&dock, draw);
        self.agent.connections.dock = Some(dock);
        result
    }

    /// Runs `draw` with the docked session of `dock` in place of the main one.
    pub(super) fn with_docked<R>(
        &mut self,
        dock: &DockBinding,
        draw: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let secondary = self
            .agent
            .connections
            .docked
            .remove(&dock.key)
            .expect("selected dock has its own session");
        let primary = std::mem::replace(&mut self.agent.acp, secondary);
        let primary_terminal = self.agent.terminal_id.take();
        let primary_key = self.agent.connections.active.replace(dock.key.clone());
        let primary_selection = self.agent.connections.selection.replace(dock.name.clone());
        self.agent.connections.drawing_dock = true;
        let result = draw(self);
        self.agent.connections.drawing_dock = false;
        self.agent.connections.selection = primary_selection;
        self.agent.connections.active = primary_key;
        let secondary = std::mem::replace(&mut self.agent.acp, primary);
        self.agent.terminal_id = primary_terminal;
        self.agent
            .connections
            .docked
            .insert(dock.key.clone(), secondary);
        result
    }

    pub(crate) fn in_split_dock(&self) -> bool {
        self.agent.connections.drawing_dock
    }
}
