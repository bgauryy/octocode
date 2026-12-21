use super::LoginEndpoints;
use octocode_github::{ProviderError, ProviderErrorKind};
use octocode_io::cancellation::Cancellation;
use octocode_runtime_base::civil_date::unix_secs;
use reqwest::header::{ACCEPT, USER_AGENT};
use std::{
    future::Future,
    time::{Duration, Instant},
};

pub(super) const LOGIN_HTTP_TIMEOUT: Duration =
    octocode_runtime_base::execution::RuntimeLimits::DEFAULT.network_timeout;

const LOGIN_MAX_BODY_BYTES: usize = 256 * 1024;

/// The OAuth web-origin client (device code, polling, refresh) for
/// `endpoints`, pooled per Tokio runtime and proxy setting: a loopback origin
/// is reached directly, any other through the user's system proxy
/// ([`octocode_github::proxy_for`]). Admission goes through the executor's
/// `auth` group.
pub(super) fn login_client(endpoints: &LoginEndpoints) -> Result<reqwest::Client, ProviderError> {
    static CLIENTS: crate::RuntimeClients<octocode_io::http::Proxy> = crate::RuntimeClients::new(4);
    let proxy = url::Url::parse(&endpoints.web_origin)
        .map_or(octocode_io::http::Proxy::System, |origin| {
            octocode_github::proxy_for(&origin)
        });
    CLIENTS.get(proxy, || {
        // Never follow redirects: a 307/308 would replay the device-code,
        // poll, or refresh-token body to wherever `Location` points.
        octocode_io::http::client(&octocode_io::http::ClientPolicy {
            timeout: Some(LOGIN_HTTP_TIMEOUT),
            proxy,
            ..octocode_io::http::ClientPolicy::default()
        })
        .map_err(|_| {
            ProviderError::new(
                ProviderErrorKind::Transport,
                "failed to initialize login HTTP client",
            )
        })
    })
}

/// POST an OAuth form to the web origin; a transport failure or redirect
/// fails as `what`.
pub(super) async fn post_form(
    client: &reqwest::Client,
    endpoints: &LoginEndpoints,
    path: &str,
    form: String,
    what: &str,
) -> Result<reqwest::Response, ProviderError> {
    client
        .post(format!("{}{path}", endpoints.web_origin))
        .header(ACCEPT, "application/json")
        .header(USER_AGENT, octocode_github::HTTP_USER_AGENT)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form)
        .send()
        .await
        .map_err(|_| ProviderError::new(ProviderErrorKind::Transport, format!("{what} failed")))
        .and_then(|response| reject_redirect(response, what))
}

/// OAuth endpoints answer directly; any 3xx is refused instead of followed.
fn reject_redirect(
    response: reqwest::Response,
    what: &str,
) -> Result<reqwest::Response, ProviderError> {
    let status = response.status();
    if status.is_redirection() {
        let mut error = ProviderError::new(
            ProviderErrorKind::RedirectDenied,
            format!(
                "{what} was redirected (HTTP {}); OAuth requests do not follow redirects",
                status.as_u16()
            ),
        );
        error.status = Some(status.as_u16());
        return Err(error);
    }
    Ok(response)
}

pub(super) fn login_cancelled() -> ProviderError {
    ProviderError::new(ProviderErrorKind::Cancelled, "GitHub login cancelled")
}

/// Read and decode an OAuth JSON response body through the bounded reader
/// (handling `Content-Encoding: gzip` and enforcing the login deadline,
/// cancellation, and body-size bound).
pub(super) async fn read_login_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    cancellation: &Cancellation,
    invalid_msg: &'static str,
) -> Result<T, ProviderError> {
    let budget = octocode_io::budget::RequestBudget::new(
        Instant::now() + LOGIN_HTTP_TIMEOUT,
        cancellation.clone(),
        LOGIN_MAX_BODY_BYTES,
    );
    let bytes = octocode_io::retry::read_bounded(response, &budget, LOGIN_MAX_BODY_BYTES)
        .await
        .map_err(|error| match error {
            octocode_io::retry::BodyError::Stopped(octocode_io::budget::BudgetStop::Cancelled) => {
                login_cancelled()
            }
            octocode_io::retry::BodyError::Stopped(octocode_io::budget::BudgetStop::Deadline)
            | octocode_io::retry::BodyError::Transport => {
                ProviderError::new(ProviderErrorKind::Transport, invalid_msg)
            }
            octocode_io::retry::BodyError::Decode | octocode_io::retry::BodyError::TooLarge => {
                ProviderError::new(ProviderErrorKind::Decode, invalid_msg)
            }
        })?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ProviderError::new(ProviderErrorKind::Decode, invalid_msg))
}

/// Run one OAuth call under the host's `auth` throttling group (anonymous
/// key: these calls authenticate with the client id, not a token).
pub(super) async fn auth_call<T>(
    endpoints: &LoginEndpoints,
    cancellation: &Cancellation,
    call: impl Future<Output = Result<T, ProviderError>>,
) -> Result<T, ProviderError> {
    let origin = url::Url::parse(&endpoints.api_origin)
        .or_else(|_| url::Url::parse(&endpoints.web_origin))
        .map_err(|_| {
            ProviderError::new(
                ProviderErrorKind::Configuration,
                "invalid GitHub login origin",
            )
        })?;
    let budget = octocode_github::GitHubBudget::global();
    let deadline = Instant::now() + LOGIN_HTTP_TIMEOUT * 2;
    let _admission = budget.admit_auth(&origin, deadline, cancellation).await?;
    tokio::select! {
        _ = cancellation.cancelled() => Err(login_cancelled()),
        result = call => result,
    }
}

pub(super) fn device_code_form(client_id: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("scope", "repo read:org gist")
        .finish()
}

pub(super) fn token_poll_form(client_id: &str, device_code: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("device_code", device_code)
        .append_pair("grant_type", "urn:ietf:params:oauth:grant-type:device_code")
        .finish()
}

pub(super) fn refresh_token_form(client_id: &str, refresh_token: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("client_id", client_id)
        .append_pair("refresh_token", refresh_token)
        .finish()
}

pub(super) fn parse_granted_scopes(value: &str) -> Vec<String> {
    value
        .split([',', ' '])
        .map(str::trim)
        .filter(|scope| !scope.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn rfc3339_now() -> String {
    octocode_runtime_base::civil_date::iso8601_secs(unix_secs())
}

/// The RFC 3339 instant `seconds` after `now`.
pub(super) fn expires_after(now: i64, seconds: u64) -> String {
    octocode_runtime_base::civil_date::iso8601_secs(now.saturating_add_unsigned(seconds))
}
