//! The row of CLI sessions under the mode switch: one tab each, marked with its CLI's icon
//! and a dot while it runs, and a New session menu that lists the installed CLIs.
use egui::{Popup, Ui};
use tiny_core::agent::cli::headless::Provider;
use tiny_ui::design::{self, toolbar};
use tiny_ui::{icons, providers};

use crate::app::App;
use crate::shell::smoke::publish_button;
use std::path::PathBuf;

impl App {
    pub(super) fn cli_session_strip(&mut self, ui: &mut Ui) {
        self.attach_cli_history();
        if self.agent.all_sessions.open {
            return;
        }
        let catalog = self.agent.cli_chat.shown(&self.config.cli_chat.disabled);
        let discovering = self.agent.cli_chat.discovering();
        let mut bar = toolbar::tab_row(ui, |ui| {
            let new = ui.add(design::IconButton::new(icons::NEW, "New CLI session"));
            publish_button(ui.ctx(), "New CLI session", new.rect);
            if new.clicked() {
                self.agent.cli_chat.discover(ui.ctx());
            }
            Popup::menu(&new).show(|ui| {
                if let Some(provider) = provider_choices(ui, &catalog, discovering, None) {
                    self.agent.cli_chat.new_session(provider);
                    self.agent.cli_chat.focus = true;
                    ui.close();
                }
            });
        });
        let state = &mut self.agent.cli_chat;
        let mut chosen = None;
        let mut closed = None;
        let many = state.sessions.len() > 1;
        // A session that just became active scrolls into view once, not on every frame.
        let shown = bar.make_persistent_id("cli-session-shown");
        let active_id = state.active().id;
        let reveal = bar.data(|d| d.get_temp::<u64>(shown)) != Some(active_id);
        bar.data_mut(|d| d.insert_temp(shown, active_id));
        // Several tabs share the row: each title is shorter so the others stay in sight.
        let chars = if many { 14 } else { 28 };
        toolbar::tabs(&mut bar, "cli-sessions", |ui| {
            for (at, session) in state.sessions.iter().enumerate() {
                let glyph = providers::executable_icon(Some(session.provider.executable()))
                    .unwrap_or(icons::MORE);
                let title = format!("{glyph} {}", session.title(chars));
                let tip = format!(
                    "{} · {}",
                    super::view::provider_label(session.provider),
                    if session.running() {
                        session.phase.label()
                    } else {
                        format!("{} turns", session.turns.len())
                    }
                );
                let kind = if many {
                    design::TabKind::Panel
                } else {
                    design::TabKind::View
                };
                let tab = design::tab(
                    ui,
                    kind,
                    &title,
                    at == state.active,
                    session.running(),
                    &tip,
                );
                publish_button(ui.ctx(), &format!("cli-session:{at}"), tab.response.rect);
                if reveal && at == state.active {
                    tab.response.scroll_to_me(Some(egui::Align::Center));
                }
                if tab.close {
                    closed = Some(at);
                } else if tab.response.clicked() {
                    chosen = Some(at);
                }
            }
        });
        if let Some(at) = closed {
            state.close(at);
        } else if let Some(at) = chosen {
            state.active = at;
            state.focus = true;
        }
    }
}

/// The CLIs as menu rows, the missing ones disabled with how to get them. Returns the one
/// clicked. `current` marks the chosen row.
pub(crate) fn provider_choices(
    ui: &mut Ui,
    catalog: &[(Provider, Option<PathBuf>)],
    discovering: bool,
    current: Option<Provider>,
) -> Option<Provider> {
    if discovering {
        ui.weak("Checking installed CLIs…");
    }
    let mut picked = None;
    for (provider, path) in catalog {
        let mut label = super::view::provider_label(*provider);
        if path.is_none() {
            label.push_str(" · not installed");
        }
        let row = ui.add_enabled(
            path.is_some(),
            egui::Button::selectable(current == Some(*provider), label),
        );
        publish_button(
            ui.ctx(),
            &format!("cli-provider:{}", provider.name()),
            row.rect,
        );
        let row = row.on_hover_text(path.as_ref().map_or_else(
            || format!("Install `{}`, then refresh", provider.executable()),
            |path| format!("{}\nUses the CLI's existing login", path.display()),
        ));
        if row.clicked() {
            picked = Some(*provider);
        }
    }
    picked
}
