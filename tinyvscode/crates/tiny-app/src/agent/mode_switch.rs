//! The right panel's two ways to chat, kept apart by one switch at its top: Tiny Agent,
//! tinyeditor's own harness calling a model API with a profile's key, and CLI, an installed
//! agent CLI (Claude Code, Codex, Cursor…) run headless with its own login.
use eframe::egui::Ui;

use crate::app::App;
use crate::app::ui_state::RightPanelFocus;
use crate::shell::smoke::publish_button;
use tiny_ui::design::{self, toolbar};

const CHAT_MODE: &str = "chat.mode.v1";
const TINY_AGENT: &str = "tiny-agent";

/// Which side of the switch a chat runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChatMode {
    TinyAgent,
    Cli,
}

impl ChatMode {
    fn label(self) -> &'static str {
        match self {
            Self::TinyAgent => "Tiny Agent",
            Self::Cli => "CLI",
        }
    }
    fn tip(self) -> &'static str {
        match self {
            Self::TinyAgent => {
                "Tiny Agent · tinyeditor's own harness: calls the model API with your profile's key"
            }
            Self::Cli => {
                "CLI · runs an installed agent CLI (Claude Code, Codex, Cursor…) headless with its own login"
            }
        }
    }
    /// The name a scripted run clicks.
    pub(crate) fn button(self) -> &'static str {
        match self {
            Self::TinyAgent => "Chat mode: Tiny Agent",
            Self::Cli => "Chat mode: CLI",
        }
    }
}

impl App {
    pub(crate) fn chat_mode(&self) -> ChatMode {
        if self.agent.cli_chat.open {
            ChatMode::Cli
        } else {
            ChatMode::TinyAgent
        }
    }

    /// The switch on the left of the row, then `actions` laid out from the right.
    pub(crate) fn chat_mode_row(&mut self, ui: &mut Ui, actions: impl FnOnce(&mut Self, &mut Ui)) {
        let mut bar = toolbar::tab_row(ui, |ui| {
            actions(self, ui);
            self.sessions_toggle(ui);
        });
        let current = self.chat_mode();
        let mut picked = None;
        for mode in [ChatMode::TinyAgent, ChatMode::Cli] {
            let segment = design::segment(&mut bar, mode.label(), mode.tip(), mode == current);
            publish_button(bar.ctx(), mode.button(), segment.rect);
            if segment.clicked() {
                picked = Some(mode);
            }
        }
        if let Some(mode) = picked {
            self.set_chat_mode(mode);
        }
    }

    /// Shows that side of the panel. Tiny Agent starts its harness only for a profile it runs
    /// in the panel; a terminal profile is not launched from here.
    pub(crate) fn set_chat_mode(&mut self, mode: ChatMode) {
        if mode == self.chat_mode() {
            return;
        }
        match mode {
            ChatMode::Cli => self.open_cli_chat(),
            ChatMode::TinyAgent => self.open_tiny_agent_chat(),
        }
    }

    /// The top-bar chat button reopens the side the user last chatted on, across restarts.
    pub(crate) fn open_last_chat(&mut self) {
        let saved = self
            .store
            .as_ref()
            .and_then(|store| store.choice(CHAT_MODE).ok().flatten());
        if saved.as_deref() == Some(TINY_AGENT) {
            self.open_tiny_agent_chat();
        } else {
            self.open_cli_chat();
        }
    }

    fn open_tiny_agent_chat(&mut self) {
        self.agent.cli_chat.open = false;
        self.show_agent_panel = true;
        self.ui_state.right_panel_focus = RightPanelFocus::Agent;
        self.remember_chat_mode(ChatMode::TinyAgent);
        if self.structured_profile_selected() && !self.restricted {
            self.open_agent();
        }
    }

    pub(crate) fn remember_chat_mode(&self, mode: ChatMode) {
        let value = match mode {
            ChatMode::TinyAgent => TINY_AGENT,
            ChatMode::Cli => "cli",
        };
        if let Some(store) = &self.store {
            // Losing this only reopens the default side next time.
            let _ = store.set_choice(CHAT_MODE, Some(value));
        }
    }
}

impl App {
    /// The Tiny Agent side runs nothing of its own until an API (or ACP) profile is chosen:
    /// a terminal profile only launches an external CLI in a terminal tab.
    pub(crate) fn tiny_agent_needs_setup(&self) -> bool {
        !self.structured_profile_selected() && self.agent.acp.client.is_none()
    }

    /// What the Tiny Agent side needs before it can chat: an API provider, an API profile
    /// to choose when one exists, or the CLI side instead.
    pub(crate) fn tiny_agent_setup(&mut self, ui: &mut Ui) {
        let has_api = self
            .config
            .agent
            .profiles
            .values()
            .any(|profile| profile.kind == tiny_core::config::AgentKind::Api);
        let on_accent = self.theme.on_accent();
        let mut open_settings = false;
        let mut use_cli = false;
        design::padded(ui, |ui| {
            ui.add_space(design::UNIT * 2.0);
            design::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong("Tiny Agent runs on a model API");
                let about = if has_api {
                    "Pick an API profile in the agent picker above to chat with tinyeditor's own \
                     agent. The current profile only launches a CLI in a terminal."
                } else {
                    "tinyeditor's own agent calls a model API with your key. Add a provider \
                     (Anthropic, OpenAI, Gemini, a local model) or load your Pi models.json."
                };
                ui.label(
                    egui::RichText::new(about)
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_space(design::UNIT * 2.0);
                ui.horizontal_wrapped(|ui| {
                    let label = if has_api {
                        "API settings"
                    } else {
                        "Set up API provider"
                    };
                    let setup = design::primary_button(ui, label, on_accent, 0.0);
                    publish_button(ui.ctx(), "Set up API provider", setup.rect);
                    open_settings = setup.clicked();
                    let cli = design::button(ui, "Use a CLI instead");
                    publish_button(ui.ctx(), "Use a CLI instead", cli.rect);
                    use_cli = cli.clicked();
                });
            });
        });
        if open_settings {
            self.actions.push(crate::app::Action::OpenApiSettings);
        }
        if use_cli {
            self.set_chat_mode(ChatMode::Cli);
        }
    }
}

#[cfg(test)]
mod tests;
