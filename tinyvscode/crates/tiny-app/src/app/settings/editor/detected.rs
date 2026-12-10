//! The coding-agent CLIs found on this machine, as the CLI side of the agent panel finds
//! them: the page shows what that lookup (`CliChat::discover`, off the UI thread) left in
//! its catalog and asks for a new lookup when it opens and on Refresh. Each installed CLI
//! has a field for the extra arguments it gets (`[cli_chat.args]`) and its sign-in state,
//! read again after each lookup and, once a sign-in or sign-out ran from here, whenever the
//! window or the page comes back into view.
use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{RichText, Ui};
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{ApiPreset, CliChatConfig};
use tiny_ui::design;

use super::layout;

#[derive(Default)]
pub(super) struct DetectedClis {
    /// Each headless provider with the executable found for it.
    pub(super) found: Vec<(Provider, Option<PathBuf>)>,
    /// The lookup is still running.
    pub(super) searching: bool,
    /// The page wants a new lookup: set when it opens and on Refresh, taken by the app.
    pub(super) wanted: bool,
    /// The arguments typed for an executable and not saved yet: being typed, or refused
    /// because they do not split. Reload drops them.
    pub(super) args: BTreeMap<&'static str, String>,
    /// The API key being typed for an executable; taken when stored.
    pub(super) keys: BTreeMap<&'static str, String>,
    /// A sign-in or sign-out the person asked for, run by the app in a terminal tab.
    pub(super) login: Option<(Provider, PathBuf, Login)>,
    /// Each installed CLI's sign-in state.
    pub(super) accounts: crate::agent::cli_chat::accounts::Accounts,
    /// What the last frame saw: a lookup running, the window focused, the frame number.
    seen: (bool, bool, u64),
    /// A sign-in or sign-out ran from this page, so its state may change in the terminal.
    awaiting: bool,
}

/// Which of the vendor's own commands a terminal tab runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Login {
    In,
    Out,
}

impl Login {
    /// The words after the executable.
    pub(super) fn words(self, provider: Provider) -> &'static [&'static str] {
        match self {
            Self::In => provider.sign_in(),
            Self::Out => provider.sign_out(),
        }
    }

    /// The terminal tab's title.
    pub(super) fn title(self, provider: Provider) -> String {
        match self {
            Self::In => format!("Sign in to {}", provider.name()),
            Self::Out => format!("Sign out of {}", provider.name()),
        }
    }
}

/// What the page saves for the CLIs.
pub(super) enum CliEdit {
    Config(CliChatConfig),
    Api(ApiPreset),
    /// An executable's API key to store, or `None` to forget it.
    Key(&'static str, Option<String>),
}

impl DetectedClis {
    pub(super) fn opened() -> Self {
        Self {
            wanted: true,
            ..Self::default()
        }
    }

    /// Draws the CLIs found and an arguments field for each installed one; returns `cli`
    /// with the arguments of one executable changed, to save, when its field was left with
    /// arguments that split and differ from the saved ones.
    pub(super) fn show(&mut self, ui: &mut Ui, cli: &CliChatConfig) -> Option<CliEdit> {
        self.check_accounts(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Detected on this machine").strong());
            if layout::button_if(ui, !self.searching, "Refresh").clicked() {
                self.wanted = true;
            }
        });
        layout::note(
            ui,
            "The CLI side of the agent panel uses these directly, with their own login.",
        );
        if self.searching {
            design::panel::loading(ui, "Looking for installed CLIs…");
            return None;
        }
        let mut next = None;
        for (provider, path) in &self.found {
            design::card(ui).show(ui, |ui| {
                let name =
                    tiny_ui::providers::cli_label(provider.name(), Some(provider.executable()));
                let detail = path
                    .as_deref()
                    .map_or_else(|| missing(*provider), super::pi_import::home_relative);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name.as_ref());
                    if let Some(version) = self.accounts.version(*provider) {
                        ui.weak(version);
                    }
                    ui.weak(detail);
                });
                if let Some(path) = path {
                    let executable = provider.executable();
                    let draft = self.keys.entry(executable).or_default();
                    let account = super::cli_account::controls(
                        ui,
                        *provider,
                        cli,
                        draft,
                        self.accounts.get(*provider),
                    );
                    match account {
                        Some(super::cli_account::Account::Config(changed)) => {
                            next = Some(CliEdit::Config(changed));
                        }
                        Some(super::cli_account::Account::Key(key)) => {
                            next = Some(CliEdit::Key(executable, key));
                        }
                        Some(action) => {
                            let login = if matches!(action, super::cli_account::Account::SignIn) {
                                Login::In
                            } else {
                                Login::Out
                            };
                            self.login = Some((*provider, path.clone(), login));
                            self.awaiting = true;
                        }
                        None => {}
                    }
                    if let Some(args) = args_field(ui, &mut self.args, *provider, cli) {
                        let mut changed = match next.take() {
                            Some(CliEdit::Config(config)) => config,
                            edit => {
                                next = edit;
                                cli.clone()
                            }
                        };
                        if args.is_empty() {
                            changed.args.remove(executable);
                        } else {
                            changed.args.insert(executable.to_owned(), args);
                        }
                        if next.is_none() {
                            next = Some(CliEdit::Config(changed));
                        }
                    }
                }
                let preset = match provider {
                    Provider::Claude => Some(ApiPreset::ANTHROPIC),
                    Provider::Codex => Some(ApiPreset::OPENAI),
                    Provider::Antigravity => Some(ApiPreset::GEMINI),
                    Provider::OpenCode => Some(ApiPreset::OPENCODE),
                    Provider::Cursor => None,
                };
                if let Some(preset) = preset
                    && api_button(ui, preset)
                {
                    next = Some(CliEdit::Api(preset));
                }
            });
        }
        if !self.found.is_empty() {
            design::card(ui).show(ui, |ui| {
                ui.strong(format!("{}  xAI", tiny_ui::providers::XAI));
                if api_button(ui, ApiPreset::XAI) {
                    next = Some(CliEdit::Api(ApiPreset::XAI));
                }
            });
        }
        next
    }

    /// Reads the sign-in states again when a lookup just finished, and after a sign-in or
    /// sign-out from here when the window regains focus or the page is shown again.
    fn check_accounts(&mut self, ui: &Ui) {
        self.accounts.poll();
        let focused = ui.input(|i| i.focused);
        let pass = ui.ctx().cumulative_pass_nr();
        let (searching, was_focused, last_pass) = self.seen;
        let looked_up = searching && !self.searching;
        let back = (focused && !was_focused) || pass > last_pass + 1;
        self.seen = (self.searching, focused, pass);
        if looked_up || (self.awaiting && back && !self.searching) {
            self.accounts.check(ui.ctx(), &self.found);
        }
    }
}

fn api_button(ui: &mut Ui, preset: ApiPreset) -> bool {
    design::button(ui, &format!("Set up {} API", preset.label)).clicked()
}

/// The detail of a CLI not found: the vendor's install command where it is known.
fn missing(provider: Provider) -> String {
    match provider.install_hint() {
        Some(command) => format!("not installed · install with `{command}`"),
        None => format!("not installed · install `{}`", provider.executable()),
    }
}

/// The accessible name of the arguments field of the CLI called `name` (`Provider::name`).
pub(super) fn args_label(name: &str) -> String {
    format!("{name} arguments")
}

/// One CLI's arguments as one line, split like a shell. Returns the words to save when the
/// field is left (or Enter pressed) with a line that splits and differs from the saved one;
/// a line that does not split stays as typed with its error under it.
fn args_field(
    ui: &mut Ui,
    drafts: &mut BTreeMap<&'static str, String>,
    provider: Provider,
    cli: &CliChatConfig,
) -> Option<Vec<String>> {
    let executable = provider.executable();
    let saved = cli.args.get(executable).map_or(&[][..], Vec::as_slice);
    let mut line = drafts
        .get(executable)
        .cloned()
        .unwrap_or_else(|| tiny_core::lsp::join_command(saved));
    let field = ui
        .horizontal(|ui| {
            ui.label("Arguments");
            // Short of the pane's edge, where the scroll bar floats over the field.
            let width = (ui.available_width() - design::SCROLL_BAR - 2.0 * design::UNIT)
                .clamp(0.0, layout::FORM_WIDTH);
            ui.add(
                egui::TextEdit::singleline(&mut line)
                    .id_salt(("cli-args", executable))
                    .hint_text("--model <name>")
                    .desired_width(width),
            )
        })
        .inner
        .on_hover_text(format!(
            "Extra arguments for `{executable}`, before tinyeditor's own ([cli_chat.args]). \
             Quote a word with spaces; empty removes them."
        ));
    let label = args_label(provider.name());
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label(label));
    if field.changed() {
        drafts.insert(executable, line.clone());
    }
    let split = tiny_core::lsp::split_command(&line);
    if let Err(err) = &split
        && drafts.contains_key(executable)
    {
        design::panel::error(ui, &format!("{err:#}. Not saved."));
    }
    if !field.lost_focus() {
        return None;
    }
    let words = split.ok()?;
    drafts.remove(executable);
    (words != saved).then_some(words)
}
