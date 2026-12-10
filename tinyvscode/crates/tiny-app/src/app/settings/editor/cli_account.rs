//! One installed CLI's account on the Installed CLIs page: whether the agent panel offers it,
//! and what it runs on — the person's subscription, signed in by the vendor's own command in
//! a terminal tab, or an API key kept in the OS keychain (`[cli_chat] disabled`, `auth`,
//! `keys`). Its sign-in state comes from the vendor's own status command
//! ([`crate::agent::cli_chat::accounts`]).
use egui::{RichText, Ui};
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{CliAuth, CliChatConfig};
use tiny_ui::design;

use super::layout;
use crate::agent::cli_chat::accounts::{self, AccountState};
use tiny_core::agent::cli::headless::SignInState;

/// What the person did with one CLI's account controls.
pub(super) enum Account {
    /// `[cli_chat]` to save: the switch or the credential choice changed.
    Config(CliChatConfig),
    /// A key to store in the keychain, or `None` to forget the stored one.
    Key(Option<String>),
    /// Run the vendor's sign-in in a terminal tab.
    SignIn,
    /// Run the vendor's sign-out in a terminal tab.
    SignOut,
}

/// The accessible name of `name`'s switch (`Provider::name`).
pub(super) fn shown_label(name: &str) -> String {
    format!("Show {name} in the agent panel")
}

/// Draws the controls of `provider` under its row; `draft` is the key being typed and
/// `state` its sign-in state once read.
pub(super) fn controls(
    ui: &mut Ui,
    provider: Provider,
    cli: &CliChatConfig,
    draft: &mut String,
    state: Option<&AccountState>,
) -> Option<Account> {
    let executable = provider.executable();
    let mut next = None;
    let mut shown = !cli.disabled.contains(executable);
    let label = shown_label(provider.name());
    let toggle = ui.checkbox(&mut shown, "Show in the agent panel");
    crate::shell::smoke::publish_button(ui.ctx(), &label, toggle.rect);
    if toggle.changed() {
        let mut changed = cli.clone();
        if shown {
            changed.disabled.remove(executable);
        } else {
            changed.disabled.insert(executable.to_owned());
        }
        next = Some(Account::Config(changed));
    }
    if let Some(state) = state {
        let line = RichText::new(accounts::label(state));
        ui.label(match state {
            AccountState::Read(SignInState::SignedIn { .. }) => line,
            _ => line.color(ui.visuals().weak_text_color()),
        });
    }
    let auth = cli.auth.get(executable).copied().unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        for choice in CliAuth::ALL {
            let chosen = choice == auth;
            let segment = design::segment(ui, choice.label(), about(choice), chosen);
            if segment.clicked() && !chosen {
                let mut changed = cli.clone();
                if choice == CliAuth::default() {
                    changed.auth.remove(executable);
                } else {
                    changed.auth.insert(executable.to_owned(), choice);
                }
                next = Some(Account::Config(changed));
            }
        }
    });
    match auth {
        CliAuth::Subscription => {
            let command = format!("{executable} {}", provider.sign_in().join(" "));
            let signed_out = state == Some(&AccountState::Read(SignInState::SignedOut));
            ui.horizontal_wrapped(|ui| {
                let button = design::button(ui, "Sign in…")
                    .on_hover_text(format!("Runs `{command}` in a terminal tab."));
                crate::shell::smoke::publish_button(
                    ui.ctx(),
                    &format!("Sign in to {}", provider.name()),
                    button.rect,
                );
                if button.clicked() {
                    next = Some(Account::SignIn);
                }
                if !signed_out && sign_out_button(ui, provider) {
                    next = Some(Account::SignOut);
                }
                ui.label(
                    RichText::new("Its own login, kept by the CLI")
                        .color(ui.visuals().weak_text_color()),
                );
            });
        }
        CliAuth::ApiKey => next = key_row(ui, provider, cli, draft).or(next),
    }
    next
}

/// Sign out, which runs the vendor's own sign-out in a terminal tab; true when clicked.
fn sign_out_button(ui: &mut Ui, provider: Provider) -> bool {
    let command = format!(
        "{} {}",
        provider.executable(),
        provider.sign_out().join(" ")
    );
    let button = design::button(ui, "Sign out")
        .on_hover_text(format!("Runs `{command}` in a terminal tab."));
    crate::shell::smoke::publish_button(
        ui.ctx(),
        &format!("Sign out of {}", provider.name()),
        button.rect,
    );
    button.clicked()
}

fn about(choice: CliAuth) -> &'static str {
    match choice {
        CliAuth::Subscription => "The CLI's own sign-in: your plan. No API key reaches it.",
        CliAuth::ApiKey => "A key from the OS keychain (or the environment), billed per use.",
    }
}

/// The key field: store a pasted key, or forget the stored one.
fn key_row(
    ui: &mut Ui,
    provider: Provider,
    cli: &CliChatConfig,
    draft: &mut String,
) -> Option<Account> {
    let mut next = None;
    let stored = cli.keys.contains_key(provider.executable());
    ui.horizontal_wrapped(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(draft)
                .password(true)
                .id_salt(("cli-key", provider.executable()))
                .hint_text(if stored {
                    "Replace the stored key"
                } else {
                    "Paste an API key"
                })
                .desired_width(layout::FORM_WIDTH / 2.0),
        );
        let label = format!("{} API key", provider.name());
        ui.ctx()
            .accesskit_node_builder(field.id, |node| node.set_label(label));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let store = layout::button_if(ui, !draft.trim().is_empty(), "Store key");
        if (store.clicked() || enter) && !draft.trim().is_empty() {
            next = Some(Account::Key(Some(std::mem::take(draft).trim().to_owned())));
        }
        if stored && design::button(ui, "Remove key").clicked() {
            next = Some(Account::Key(None));
        }
    });
    let source = if stored {
        "Key stored in the OS keychain."
    } else {
        "No key stored: the environment's is used if set."
    };
    layout::note(
        ui,
        &format!(
            "{source} It reaches the CLI as {}.",
            provider.key_variable()
        ),
    );
    next
}
