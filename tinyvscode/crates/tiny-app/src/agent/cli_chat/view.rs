//! The CLI side of the right panel: the mode switch, the session tabs, the conversation of
//! the active session and its composer.
use super::{Outcome, Session};
use crate::app::App;
use crate::shell::smoke::publish_button;
use egui::{Margin, RichText, Ui};
use tiny_core::agent::cli::headless::{self, Request};
use tiny_ui::{design, icons, providers};

impl App {
    pub(crate) fn open_cli_chat(&mut self) {
        self.agent.cli_chat.open = true;
        self.agent.cli_chat.focus = true;
        self.agent.cli_chat.discover(&self.ctx);
        self.show_agent_panel = true;
        self.ui_state.right_panel_focus = crate::app::ui_state::RightPanelFocus::Agent;
    }
    pub(crate) fn cli_chat_panel(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        ui.painter()
            .vline(rect.left() + 0.5, rect.y_range(), design::line(ui));
        let space = ui.spacing().item_spacing.y;
        ui.spacing_mut().item_spacing.y = 0.0;
        self.cli_chat_header(ui);
        self.cli_session_strip(ui);
        ui.painter()
            .hline(rect.x_range(), ui.cursor().top(), design::line(ui));
        ui.spacing_mut().item_spacing.y = space;
        let composer = super::composer::HEIGHT;
        let body = (ui.available_height() - composer).max(design::ROW);
        let enabled = self.cli_chat_enabled();
        let suggested = self.suggested_chat_file();
        egui::Frame::NONE
            .inner_margin(Margin::symmetric(design::PAD, 0))
            .show(ui, |ui| {
                let chat =
                    ui.make_persistent_id(("cli-transcript", self.agent.cli_chat.active().id));
                ui.allocate_ui(egui::vec2(ui.available_width(), body), |ui| {
                    ui.set_min_height(body);
                    crate::agent::transcript::scroll::show(ui, chat, true, |ui| {
                        ui.add_space(design::UNIT * 2.0);
                        let state = &mut self.agent.cli_chat;
                        let installed = state.program(state.active().provider).is_some();
                        let session = state.active_mut();
                        if !enabled {
                            note(ui, "Open a trusted workspace to run a CLI agent.");
                        }
                        if session.turns.is_empty() {
                            let ready = installed && enabled;
                            let file = suggested.as_deref();
                            if let Some(prompt) = empty(ui, session.provider, ready, file) {
                                session.draft = prompt;
                                state.focus = true;
                            }
                        } else {
                            conversation(ui, session);
                        }
                        ui.add_space(design::UNIT * 2.0);
                    });
                });
                self.cli_composer(ui, enabled);
            });
    }
    pub(super) fn cli_chat_enabled(&self) -> bool {
        !self.restricted && !self.workspace_spec.is_empty()
    }
    fn cli_chat_header(&mut self, ui: &mut Ui) {
        self.chat_mode_row(ui, |app, ui| {
            let close = ui.add(design::IconButton::new(icons::CLOSE, "Hide right panel"));
            publish_button(ui.ctx(), "Hide agent panel", close.rect);
            if close.clicked() {
                app.agent.cli_chat.open = false;
                app.show_agent_panel = false;
            }
            let refresh = ui.add(design::IconButton::new(
                icons::RELOAD,
                "Find installed CLIs",
            ));
            publish_button(ui.ctx(), "Refresh CLIs", refresh.rect);
            if refresh.clicked() {
                app.agent.cli_chat.discover(ui.ctx());
            }
            let copy = !app.agent.cli_chat.active().turns.is_empty();
            if copy {
                let button = ui.add(design::IconButton::new(icons::FILES, "Copy conversation"));
                if button.clicked() {
                    ui.ctx().copy_text(app.agent.cli_chat.active().transcript());
                }
            }
        });
    }
    pub(crate) fn cli_provider_menu(&mut self, ui: &mut Ui) {
        let state = &self.agent.cli_chat;
        let chosen =
            super::strip::provider_choices(ui, &state.available, state.discovering(), None);
        if let Some(provider) = chosen {
            self.agent.cli_chat.open_provider(provider);
            self.open_cli_chat();
            ui.close();
        }
    }

    pub(crate) fn send_cli_chat(&mut self) {
        if !self.cli_chat_enabled() {
            return;
        }
        let launcher = match std::env::current_exe() {
            Ok(path) => path,
            Err(error) => {
                self.notify(error.to_string(), true);
                return;
            }
        };
        let socket = self.agent.socket().map(std::path::Path::to_owned);
        let servers = self.cli_mcp_servers();
        let cli = &self.config.cli_chat;
        let state = &mut self.agent.cli_chat;
        let provider = state.active().provider;
        let Some(program) = state.program(provider).cloned() else {
            return;
        };
        let session = state.active_mut();
        let prompt = session.draft.trim().to_owned();
        if session.running() || prompt.is_empty() {
            return;
        }
        let request = Request {
            provider,
            program,
            root: self.root.clone(),
            prompt: prompt.clone(),
            session: session.resume.clone(),
            extra_args: cli
                .args
                .get(provider.executable())
                .cloned()
                .unwrap_or_default(),
            env: Vec::new(),
            launcher,
            socket,
            servers,
            home: self.home.clone(),
            access: cli.access,
            auth: cli
                .auth
                .get(provider.executable())
                .copied()
                .unwrap_or_default(),
            key_ref: cli.keys.get(provider.executable()).cloned(),
        };
        match headless::start(request, super::CliChat::wake(&self.ctx)) {
            Ok(run) => {
                session.draft.clear();
                session.begin(prompt, run);
            }
            Err(error) => self.notify(format!("Could not start the CLI: {error:#}"), true),
        }
    }
}

pub(super) fn provider_label(provider: headless::Provider) -> String {
    providers::cli_label(provider.name(), Some(provider.executable())).into_owned()
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .small()
            .color(ui.visuals().weak_text_color()),
    );
}

/// A new session: which CLI runs it and what that means, then the same starting points the
/// Tiny Agent offers, or how to get the CLI. Returns a starting point the person clicked.
fn empty(
    ui: &mut Ui,
    provider: headless::Provider,
    ready: bool,
    file: Option<&str>,
) -> Option<String> {
    let glyph = providers::executable_icon(Some(provider.executable())).unwrap_or(icons::MORE);
    ui.vertical_centered(|ui| {
        ui.add_space(design::UNIT * 2.0);
        ui.label(RichText::new(format!("{glyph} {} CLI", provider.name())).strong());
        let about = if ready {
            format!(
                "Runs `{}` headless here with its own login, skills and tool permissions.",
                provider.executable()
            )
        } else {
            format!(
                "`{}` is not installed. Install it, then press Refresh.",
                provider.executable()
            )
        };
        note(ui, &about);
        if provider == headless::Provider::Antigravity {
            note(
                ui,
                "Antigravity uses its existing MCP configuration (.agents/mcp_config.json).",
            );
        }
    });
    ready
        .then(|| crate::agent::empty_chat::show(ui, file))
        .flatten()
}

fn conversation(ui: &mut Ui, session: &mut Session) {
    let text = ui.visuals().text_color();
    let last = session.turns.len().saturating_sub(1);
    let phase = session.phase.clone();
    let started = session.started;
    for (at, turn) in session.turns.iter_mut().enumerate() {
        ui.push_id(at, |ui| {
            crate::agent::transcript::user_bubble(ui, &turn.prompt, text);
            ui.add_space(design::UNIT * 2.0);
            if !turn.reply.is_empty() {
                turn.view
                    .show_keyed(ui, turn.reply.len() as u64, &turn.reply, &|_| None);
            }
            if at == last && turn.outcome == Outcome::Running {
                super::composer::live_status(ui, &phase, started);
            } else {
                footer(ui, turn);
            }
            ui.add_space(design::UNIT * 3.0);
        });
    }
}

/// How a finished turn ended, how long it took and what it did, with its raw output folded.
fn footer(ui: &mut Ui, turn: &super::session::Turn) {
    let mut parts = Vec::new();
    match &turn.outcome {
        Outcome::Done | Outcome::Running => {}
        Outcome::Stopped => parts.push("Stopped".to_owned()),
        Outcome::Failed(error) => {
            ui.label(
                RichText::new(format!("{} {error}", icons::ERROR))
                    .small()
                    .color(ui.visuals().error_fg_color),
            );
        }
    }
    if let Some(seconds) = turn.seconds {
        parts.push(format!("{seconds}s"));
    }
    if let Some(usage) = turn.usage {
        parts.extend(usage_parts(usage, turn.credential));
    }
    match turn.credential {
        Some(headless::Credential::SignIn) => parts.push("plan sign-in".into()),
        Some(headless::Credential::ApiKey) => parts.push("API key".into()),
        None => {}
    }
    if !turn.steps.is_empty() {
        let steps = turn.steps.len();
        parts.push(format!("{steps} step{}", if steps == 1 { "" } else { "s" }));
    }
    ui.horizontal(|ui| {
        if !turn.reply.is_empty() {
            let copy = design::toolbar::icon(ui, icons::FILES, "Copy reply");
            publish_button(ui.ctx(), "CLI copy reply", copy.rect);
            if copy.clicked() {
                ui.ctx().copy_text(turn.reply.clone());
            }
        }
        if !parts.is_empty() {
            note(ui, &parts.join(" · "));
        }
    });
    if !turn.details.is_empty() {
        egui::CollapsingHeader::new(RichText::new("Execution details").small())
            .id_salt("details")
            .show(ui, |ui| {
                if !turn.steps.is_empty() {
                    note(ui, &turn.steps.join(" → "));
                }
                if design::button(ui, "Copy details").clicked() {
                    ui.ctx().copy_text(turn.details.clone());
                }
                ui.add(
                    egui::Label::new(RichText::new(&turn.details).monospace().small())
                        .wrap()
                        .selectable(true),
                );
            });
    }
}

/// A turn's tokens for its footer: `12.5k in (10k cached) · 40 out · ≈$0.0125`. The cost is
/// the CLI's own estimate (Claude's), so it is marked as one, and left out under a plan
/// sign-in, where no per-token charge applies.
pub(super) fn usage_parts(
    usage: headless::Usage,
    credential: Option<headless::Credential>,
) -> Vec<String> {
    let count = |n: u64| match (n / 1_000, n % 1_000 / 100) {
        (0, _) => n.to_string(),
        (thousands, 0) => format!("{thousands}k"),
        (thousands, tenths) => format!("{thousands}.{tenths}k"),
    };
    let input = if usage.cached > 0 {
        format!("{} in ({} cached)", count(usage.input), count(usage.cached))
    } else {
        format!("{} in", count(usage.input))
    };
    let mut parts = vec![input, format!("{} out", count(usage.output))];
    if let Some(cost) = usage
        .cost_usd
        .filter(|_| credential != Some(headless::Credential::SignIn))
    {
        let cost = format!("{cost:.4}");
        parts.push(format!(
            "≈${}",
            cost.trim_end_matches('0').trim_end_matches('.')
        ));
    }
    parts
}
