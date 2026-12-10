//! Each installed CLI's sign-in state, read by the vendor's own status command on its own
//! thread (`check_sign_in`), for the Providers page. Nothing here reads a token.
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use tiny_core::agent::cli::headless::{Provider, STATUS_TIMEOUT, SignInState, check_sign_in};

/// One CLI's sign-in state as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountState {
    /// Its status command is running.
    Checking,
    Read(SignInState),
}

#[derive(Default)]
pub(crate) struct Accounts {
    states: Vec<(Provider, AccountState)>,
    versions: Vec<(Provider, String)>,
    replies: Option<Receiver<(Provider, SignInState, Option<String>)>>,
}

impl Accounts {
    /// Runs the status command of each installed CLI in `found`, each on its own thread; a
    /// CLI no longer installed is dropped. A check already running is replaced: its late
    /// answers are not read.
    pub(crate) fn check(&mut self, ctx: &egui::Context, found: &[(Provider, Option<PathBuf>)]) {
        let (tx, rx) = mpsc::channel();
        self.states.clear();
        self.versions.clear();
        for (provider, path) in found {
            let Some(program) = path.clone() else {
                continue;
            };
            self.states.push((*provider, AccountState::Checking));
            let (tx, ctx, provider) = (tx.clone(), ctx.clone(), *provider);
            let spawned = std::thread::Builder::new()
                .name("cli-sign-in-status".into())
                .spawn(move || {
                    let state = check_sign_in(provider, &program, STATUS_TIMEOUT);
                    let version = program
                        .to_str()
                        .zip(program.parent())
                        .and_then(|(program, directory)| {
                            tiny_core::lsp::detect::installed_version(program, directory)
                        })
                        .map(|(_, version)| version)
                        .filter(|version| !version.is_empty());
                    let _ = tx.send((provider, state, version));
                    ctx.request_repaint();
                });
            if spawned.is_err() {
                let reason = "Could not start a thread to read the sign-in state.".to_owned();
                self.set(provider, AccountState::Read(SignInState::Unknown(reason)));
            }
        }
        self.replies = Some(rx);
    }

    /// Takes the answers that arrived.
    pub(crate) fn poll(&mut self) {
        let Some(rx) = &self.replies else {
            return;
        };
        let answers: Vec<_> = rx.try_iter().collect();
        for (provider, state, version) in answers {
            if let Some(version) = version {
                self.versions.push((provider, version));
            }
            self.set(provider, AccountState::Read(state));
        }
    }

    pub(crate) fn version(&self, provider: Provider) -> Option<&str> {
        self.versions
            .iter()
            .find(|(p, _)| *p == provider)
            .map(|(_, v)| v.as_str())
    }

    /// The state of `provider`, once a check included it.
    pub(crate) fn get(&self, provider: Provider) -> Option<&AccountState> {
        self.states
            .iter()
            .find(|(p, _)| *p == provider)
            .map(|(_, state)| state)
    }

    /// Sets the state of `provider` (tests set one without running a command).
    pub(crate) fn set(&mut self, provider: Provider, account: AccountState) {
        match self.states.iter_mut().find(|(p, _)| *p == provider) {
            Some((_, state)) => *state = account,
            None => self.states.push((provider, account)),
        }
    }
}

/// The line a CLI's row shows for `account`.
pub(crate) fn label(account: &AccountState) -> String {
    match account {
        AccountState::Checking => "Checking sign-in…".to_owned(),
        AccountState::Read(SignInState::SignedOut) => "Signed out".to_owned(),
        AccountState::Read(SignInState::Unknown(hint)) => hint.clone(),
        AccountState::Read(SignInState::SignedIn { account, plan }) => {
            let mut line = "Signed in".to_owned();
            if let Some(account) = account {
                line.push_str(" · ");
                line.push_str(account);
            }
            if let Some(plan) = plan {
                line = format!("{line} ({plan})");
            }
            line
        }
    }
}
