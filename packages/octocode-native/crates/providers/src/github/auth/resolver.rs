//! One lazy selection flow for tool requests and read-only auth inspection.
mod backend;
mod call;
use super::super::login;
use super::{StoredCredentials, configured_credential_host, normalize_host};
use backend::{AuthBackend, SystemBackend};
pub use call::CallSelection;
use octocode_github::{CredentialSource, ProviderError, ProviderErrorKind, ResolvedCredential};
use octocode_io::budget::{BudgetStop, RequestBudget};
use octocode_runtime_base::config::ConfigOutput;
use secrecy::ExposeSecret;
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// The result-note kind of [`ANONYMOUS_WARNING`].
const TOKEN_MISSING: &str = "github-token-missing";

/// What every anonymous call tells the agent, in its reply's `warnings`:
/// what it cannot reach, and how the user adds a token. Each call says it,
/// so a runtime the warm server shares between sessions cannot use it up.
const ANONYMOUS_WARNING: &str = concat!(
    "No GitHub token: public repos only, 60 requests/hour, no code search, job logs or alerts. ",
    "Tell the user once: `",
    octocode_runtime_base::github_login_command!(),
    "`, or GITHUB_TOKEN in the MCP server's env, then restart. ",
    "Guide: ",
    octocode_runtime_base::github_token_guide!()
);

/// Where a login GitHub refused came from, and GitHub's own words.
type Refused = (&'static str, Box<str>);

/// What a call that ran anonymously because GitHub refused the login says in
/// place of [`ANONYMOUS_WARNING`]: there is a token, and why it is not used.
fn refused_warning((login, said): &Refused) -> String {
    format!(
        "GitHub refused the {login} login ({}); this call ran without it: public repos only, 60 requests/hour, no code search, job logs or alerts. Tell the user once: `{}`.",
        said.trim().trim_end_matches('.'),
        super::super::GITHUB_LOGIN_COMMAND,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// What the sources hold, refused or not (`auth status`).
    Inspect,
    /// The credential a request sends: never one GitHub refused, refreshed
    /// when due.
    Request,
    /// Who a request would read as now, with no refresh and no network: an
    /// expired login stands for what it refreshes to.
    Identity,
}

#[derive(Clone)]
pub struct AuthSelection {
    pub credential: ResolvedCredential,
    pub username: Option<String>,
}
impl AuthSelection {
    /// Preserve the CLI's existing public labels independently of internal sources.
    pub fn source_label(&self) -> &'static str {
        match self.credential.source {
            CredentialSource::Override | CredentialSource::Environment => "env",
            CredentialSource::Storage => "platform",
            CredentialSource::Home => "octocode-storage",
            CredentialSource::GhCli => "gh-cli",
        }
    }
    pub fn token(&self) -> &str {
        self.credential.expose_secret()
    }
}

pub struct Authentication {
    config: Arc<ConfigOutput>,
    /// Host partitions of the tokens GitHub rejected in this process, each
    /// with what GitHub said: this process does not send it again, so a later
    /// request has no answer of its own to state. A rejected stored or `gh`
    /// token is skipped, so the next request falls back as a fresh selection
    /// would instead of sending it again.
    rejected: Mutex<HashMap<octocode_github::Partition, Box<str>>>,
    /// Host partitions of the expired tokens whose refresh failed: a request
    /// read with the next source, so they identify nothing it saved. Each
    /// request still tries the refresh, which replaces the token.
    unrefreshed: Mutex<HashSet<octocode_github::Partition>>,
    /// The wall clock token expiry is judged by; tests move it forward
    /// instead of sleeping past a refresh time.
    now: fn() -> SystemTime,
}
impl Authentication {
    pub fn new(config: Arc<ConfigOutput>) -> Self {
        Self {
            config,
            rejected: Mutex::default(),
            unrefreshed: Mutex::default(),
            now: SystemTime::now,
        }
    }
    /// Whether `stored`'s access token is due for a refresh now.
    fn expired(&self, stored: &StoredCredentials) -> bool {
        login::refresh_due(stored).is_some_and(|due| (self.now)() >= due)
    }
    /// GitHub rejected `credential` for `host` (HTTP 401): subsequent
    /// requests skip it while selecting from the current credential sources,
    /// and one with no other source repeats what GitHub `said`.
    pub fn reject(&self, host: &str, credential: Option<&ResolvedCredential>, said: &str) {
        let host = normalize_host(host);
        if let Some(credential) = credential {
            self.rejected
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    octocode_github::Partition::new(host.as_str(), Some(credential.secret())),
                    said.into(),
                );
        }
    }
    fn unrefreshed(&self) -> std::sync::MutexGuard<'_, HashSet<octocode_github::Partition>> {
        self.unrefreshed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn is_rejected(&self, host: &str, token: &str) -> bool {
        self.rejection(host, token).is_some()
    }
    /// What GitHub said when it rejected `token`, if it did.
    fn rejection(&self, host: &str, token: &str) -> Option<Box<str>> {
        self.rejected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&partition(host, token))
            .cloned()
    }
    pub async fn resolve(
        &self,
        host: &str,
        mode: AuthMode,
        budget: &RequestBudget,
    ) -> Result<Option<AuthSelection>, ProviderError> {
        self.resolve_with(
            host,
            mode,
            budget,
            &SystemBackend {
                config: &self.config,
            },
        )
        .await
    }
    /// The identity a request would have now, without token refresh or network
    /// access. It selects as a request does, past the stored and `gh` logins
    /// GitHub refused: else the pages an anonymous call saves after a refusal
    /// would never open. What a refused credential read matches no identity.
    async fn inspect_identity_with(
        &self,
        host: &str,
        budget: &RequestBudget,
        backend: &impl AuthBackend,
    ) -> Result<String, ProviderError> {
        let selection = match self
            .resolve_with(host, AuthMode::Identity, budget, backend)
            .await
        {
            // No usable store: a request selected nothing and ran anonymously
            // (see `resolve_stored`), so what it saved resumes as anonymous.
            Err(error) if error.kind == ProviderErrorKind::CredentialStoreUnavailable => None,
            selection => selection?,
        };
        self.selection_identity(host, selection.as_ref())
    }

    /// The identity of `selection`, refused when this runtime saw GitHub reject it.
    fn selection_identity(
        &self,
        host: &str,
        selection: Option<&AuthSelection>,
    ) -> Result<String, ProviderError> {
        if let Some(selected) = selection {
            self.check_not_rejected(host, selected.token())?;
        }
        Ok(octocode_github::Partition::new(
            host,
            selection.map(|selected| selected.credential.secret()),
        )
        .identity()
        .to_owned())
    }

    fn check_not_rejected(&self, host: &str, token: &str) -> Result<(), ProviderError> {
        let Some(said) = self.rejection(host, token) else {
            return Ok(());
        };
        let mut error = ProviderError::new(
            ProviderErrorKind::Authentication,
            format!("{said} (GitHub's answer to an earlier request; this call did not ask again)"),
        );
        // GitHub's own status: the words are its answer, not a local guess.
        error.status = Some(401);
        Err(error)
    }

    async fn resolve_with(
        &self,
        host: &str,
        mode: AuthMode,
        budget: &RequestBudget,
        backend: &impl AuthBackend,
    ) -> Result<Option<AuthSelection>, ProviderError> {
        budget.check().map_err(resolution_stopped)?;
        let host = normalize_host(host);
        if let Some(token) = self.config.token.as_ref()
            && configured_credential_host(&self.config.resolved.github.api_url)
                .is_some_and(|configured| configured == host)
        {
            if mode != AuthMode::Inspect {
                // An explicit environment token never falls back to another account.
                // Refuse it before provider work, just as saved identity checks do.
                self.check_not_rejected(&host, token.token())?;
            }
            return Ok(Some(AuthSelection {
                credential: ResolvedCredential::new(token.token(), CredentialSource::Environment),
                username: None,
            }));
        }
        self.resolve_stored(&host, mode, budget, backend).await
    }
    async fn resolve_stored(
        &self,
        host: &str,
        mode: AuthMode,
        budget: &RequestBudget,
        backend: &impl AuthBackend,
    ) -> Result<Option<AuthSelection>, ProviderError> {
        let host = host.to_owned();
        // Keychain calls are blocking OS operations. Await their worker to completion,
        // then check the budget before starting any further I/O. Expiry is
        // checked before rejection: GitHub rejecting an expired token is a
        // reason to refresh it, not to skip it.
        let mut refused_login: Option<Refused> = None;
        let mut stored = backend.load(&host).await;
        if let Ok(Some((login, _))) = &stored
            && mode != AuthMode::Inspect
            && !self.expired(login)
            && let Some(said) = self.rejection(&host, &login.token.token)
        {
            refused_login = Some(("saved", said));
            stored = Ok(None);
        }
        if let Ok(Some((login, _))) = &stored
            && mode == AuthMode::Identity
            && self.expired(login)
            && self
                .unrefreshed()
                .contains(&partition(&host, &login.token.token))
        {
            stored = Ok(None);
        }
        budget.check().map_err(resolution_stopped)?;
        let mut storage_error = None;
        match stored {
            Ok(Some((stored, source))) if mode != AuthMode::Request || !self.expired(&stored) => {
                return Ok(Some(stored_selection(stored, source)));
            }
            Ok(Some((due, source))) => {
                let client_id = Some(login::client_id_for_host(
                    &host,
                    self.config.env_value(
                        octocode_runtime_base::config::environment::OCTOCODE_GITHUB_CLIENT_ID,
                    ),
                ))
                .filter(|id| !id.is_empty());
                let refreshed = match client_id {
                    Some(client_id) => {
                        bounded(budget, backend.refresh(&host, client_id, source)).await
                    }
                    None => Err(ProviderError::new(
                        ProviderErrorKind::Configuration,
                        format!(
                            "{} is required to refresh GitHub Enterprise credentials",
                            octocode_runtime_base::config::environment::OCTOCODE_GITHUB_CLIENT_ID
                        ),
                    )),
                };
                match refreshed {
                    Ok(Some(stored)) => return Ok(Some(stored_selection(stored, source))),
                    Ok(None) => {} // Deleted while waiting: never reuse the stale token.
                    Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
                    Err(error) => {
                        self.unrefreshed()
                            .insert(partition(&host, &due.token.token));
                        storage_error = Some(error);
                    }
                }
            }
            Ok(None) => {}
            Err(error) => storage_error = Some(error),
        }
        budget.check().map_err(resolution_stopped)?;
        let refused = |token: &str| mode != AuthMode::Inspect && self.is_rejected(&host, token);
        if let Some(token) = backend.gh(&host, budget, &refused).await? {
            match self.rejection(&host, token.expose_secret()) {
                Some(said) if mode != AuthMode::Inspect => {
                    refused_login.get_or_insert(("gh", said));
                }
                _ => {
                    return Ok(Some(AuthSelection {
                        credential: ResolvedCredential::new(token, CredentialSource::GhCli),
                        username: None,
                    }));
                }
            }
        }
        match storage_error {
            // No token and no usable store (headless, CI, sandboxed home):
            // requests run anonymously instead of failing.
            Some(error)
                if mode == AuthMode::Request
                    && error.kind == ProviderErrorKind::CredentialStoreUnavailable =>
            {
                // With a refused login the reply names it: there is a credential.
                if refused_login.is_none() {
                    octocode_io::notice::raise(
                        octocode_io::notice::kind::GITHUB_ANONYMOUS,
                        anonymous_notice(&host),
                    );
                }
            }
            Some(error) => return Err(error),
            None => {}
        }
        if mode == AuthMode::Request {
            // Said once per call however many rows it sends: notes keep the
            // first of each kind.
            match &refused_login {
                Some(refused) => {
                    octocode_io::notice::raise_in_result(TOKEN_MISSING, refused_warning(refused));
                }
                None => octocode_io::notice::raise_in_result(TOKEN_MISSING, ANONYMOUS_WARNING),
            }
        }
        Ok(None)
    }
}
fn partition(host: &str, token: &str) -> octocode_github::Partition {
    octocode_github::Partition::new(host, Some(&secrecy::SecretString::from(token)))
}
fn anonymous_notice(host: &str) -> String {
    format!(
        "[octocode] warning: no GitHub credential for {host} and the secure credential store is unavailable; GitHub tools run unauthenticated (60 requests/hour). Set GITHUB_TOKEN or run {} for a higher limit. Guide: {}",
        super::super::GITHUB_LOGIN_COMMAND,
        super::super::GITHUB_TOKEN_GUIDE
    )
}
fn stored_selection(stored: StoredCredentials, source: CredentialSource) -> AuthSelection {
    AuthSelection {
        credential: ResolvedCredential::new(stored.token.token, source),
        username: (!stored.username.is_empty()).then_some(stored.username),
    }
}

/// A budget stop met while resolving a credential.
pub(super) fn resolution_stopped(stop: BudgetStop) -> ProviderError {
    match stop {
        BudgetStop::Cancelled => ProviderError::new(
            ProviderErrorKind::Cancelled,
            "GitHub credential resolution cancelled",
        ),
        BudgetStop::Deadline => ProviderError::new(
            ProviderErrorKind::Timeout,
            "GitHub credential resolution exceeded the request budget",
        ),
    }
}
/// `operation`'s result, unless `budget` stops it first. The operation is
/// boxed once, here: the wait holds it and a timeout around it, and every
/// future that awaits this one would otherwise carry that inline (a token
/// refresh is several kilobytes).
pub(super) fn bounded<T>(
    budget: &RequestBudget,
    operation: impl Future<Output = Result<T, ProviderError>>,
) -> impl Future<Output = Result<T, ProviderError>> {
    let wait = budget.wait(Box::pin(operation));
    async move { wait.await.map_err(resolution_stopped)? }
}

#[cfg(test)]
mod tests;
