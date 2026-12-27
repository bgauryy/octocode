//! The editor bridge's HTTP client: one authenticated `POST /lsp` per
//! question, over loopback.
//!
//! The bridge accepts a request only with `Host: 127.0.0.1:<port>` (a guard
//! against DNS rebinding) and its bearer token, so both are set here on every
//! call. The client sets no timeout of its own: the rung's share of the
//! request's deadline ([`Bridge::of`]) and the request's cancellation
//! ([`super::super::cancellable`]) bound each call, so a hung editor leaves
//! the other half of the request to the server and syntax rungs.
use super::lock::Lock;
use reqwest::header::{ACCEPT_ENCODING, AUTHORIZATION, CONTENT_TYPE, HOST};
use serde_json::{Value, json};
use std::time::Duration;

/// Bounded connect timeout for the loopback IDE bridge (250 ms).
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Loopback IDE bridge connect bound so a hung extension host fails over cleanly"
    )
)]
const IDE_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Bounded call cap for the loopback IDE bridge (3 s), eliminating the 300 s
/// `READ_STALL` hang past MCP timeouts when no caller deadline is set.
#[cfg_attr(
    octocode_clippy_ratchet,
    expect(
        clippy::disallowed_methods,
        reason = "Bounded loopback IDE bridge call cap preventing 300s READ_STALL stalls"
    )
)]
pub(super) const IDE_CALL_CAP: Duration = Duration::from_secs(3);

/// Upper bound on an IDE bridge JSON response body (16 MiB).
const MAX_IDE_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Why a bridge call did not produce an answer.
#[derive(Debug)]
pub(super) enum BridgeError {
    /// The bridge could not be reached or its answer could not be read.
    Transport(String),
    /// The bridge answered with an error status and its `reason`.
    Status { code: u16, reason: String },
    /// The editor did not answer within the rung's share of the request.
    TimedOut,
    /// The editor has no provider for this language.
    Unsupported,
    /// The editor holds unsaved changes for the queried document, so its
    /// coordinates would diverge from disk text and snippets.
    DirtyBuffer,
}

impl BridgeError {
    /// Whether the handle a hierarchy call carried is unknown to the editor
    /// (it forgot it), so the item must be prepared again.
    pub(super) fn is_stale_handle(&self) -> bool {
        matches!(self, Self::Status { code: 404, .. })
    }

    /// The `fellBackFrom.reason` this error stands for. Never names the token.
    pub(super) fn reason(&self) -> String {
        match self {
            Self::Transport(error) => format!("the IDE bridge could not be reached: {error}"),
            Self::Status { code, reason } => {
                let meaning = match code {
                    400 | 401 => "refused the request (stale lock file or token)",
                    404 => "no longer knows the item (it was not prepared again)",
                    422 => "could not open the document",
                    _ => "failed",
                };
                if reason.is_empty() {
                    format!("the IDE bridge {meaning} (HTTP {code})")
                } else {
                    format!("the IDE bridge {meaning} (HTTP {code}): {reason}")
                }
            }
            Self::TimedOut => "ide timed out".to_owned(),
            Self::Unsupported => "the editor has no provider for this language".to_owned(),
            Self::DirtyBuffer => "the editor has unsaved changes to this document".to_owned(),
        }
    }
}

/// A connection to one editor's bridge.
pub(super) struct Bridge {
    base: String,
    host: String,
    token: String,
    /// Bounded deadline for every bridge call (minimum of caller deadline,
    /// cancel halfway budget, and `IDE_CALL_CAP`).
    ends: std::time::Instant,
    /// SHA-256 hex digest of the disk anchor document, when available, to
    /// cross-check optional `contentSha256` from the bridge.
    anchor_sha256: Option<String>,
    /// `ide.name` of the receipt: the editor's own name.
    pub(super) ide: String,
}

impl Bridge {
    /// The bridge of `lock`, whose every call ends by `ends`.
    pub(super) fn of(lock: &Lock, ends: std::time::Instant, anchor_sha256: Option<String>) -> Self {
        let host = format!("127.0.0.1:{}", lock.port);
        Self {
            base: format!("http://{host}"),
            host,
            token: lock.token.clone(),
            ends,
            anchor_sha256,
            ide: lock.ide.clone(),
        }
    }

    /// The editor's answer (`result`) to an LSP `method` with its `params`
    /// (the fields the bridge reads beside `method`).
    pub(super) async fn ask(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        tokio::time::timeout_at(
            tokio::time::Instant::from_std(self.ends),
            self.exchange(method, params),
        )
        .await
        .unwrap_or(Err(BridgeError::TimedOut))
    }

    async fn exchange(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        let mut body = json!({ "method": method });
        if let (Some(body), Value::Object(params)) = (body.as_object_mut(), params) {
            body.extend(params);
        }
        let client = http()?;
        let mut response = client
            .post(format!("{}/lsp", self.base))
            .header(HOST, &self.host)
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(ACCEPT_ENCODING, "identity")
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    BridgeError::TimedOut
                } else {
                    BridgeError::Transport(without_url(&error))
                }
            })?;
        let code = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|error| {
            if error.is_timeout() {
                BridgeError::TimedOut
            } else {
                BridgeError::Transport(without_url(&error))
            }
        })? {
            if bytes.len().saturating_add(chunk.len()) > MAX_IDE_RESPONSE_BYTES {
                return Err(BridgeError::Transport(format!(
                    "the IDE bridge response exceeded {MAX_IDE_RESPONSE_BYTES} bytes"
                )));
            }
            bytes.extend_from_slice(&chunk);
        }
        let answer: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if code != 200 {
            let reason = answer
                .get("reason")
                .or_else(|| answer.get("error"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            return Err(BridgeError::Status { code, reason });
        }
        if answer.get("unsupported").and_then(Value::as_bool) == Some(true) {
            return Err(BridgeError::Unsupported);
        }
        if answer.get("dirty").and_then(Value::as_bool) == Some(true) {
            return Err(BridgeError::DirtyBuffer);
        }
        if let (Some(expected), Some(actual)) = (
            self.anchor_sha256.as_deref(),
            answer.get("contentSha256").and_then(Value::as_str),
        ) && !actual.eq_ignore_ascii_case(expected)
        {
            return Err(BridgeError::DirtyBuffer);
        }
        match answer {
            Value::Object(mut fields) if fields.contains_key("result") => {
                Ok(fields.remove("result").unwrap_or(Value::Null))
            }
            _ => Err(BridgeError::Transport(
                "the answer has no `result`".to_owned(),
            )),
        }
    }
}

/// The loopback client from the one HTTP constructor: no proxy (a bridge is
/// never behind one), no redirect (a service answering in its place must not
/// send paths/symbols elsewhere), a tight 250 ms connect timeout, and a 3 s
/// read timeout capping silent sockets.
fn http() -> Result<&'static reqwest::Client, BridgeError> {
    static CLIENT: std::sync::LazyLock<Result<reqwest::Client, String>> =
        std::sync::LazyLock::new(|| {
            octocode_io::http::client(&octocode_io::http::ClientPolicy {
                proxy: octocode_io::http::Proxy::Direct,
                connect_timeout: Some(IDE_CONNECT_TIMEOUT),
                read_timeout: Some(IDE_CALL_CAP),
                ..octocode_io::http::ClientPolicy::default()
            })
            .map_err(|error| error.to_string())
        });
    CLIENT
        .as_ref()
        .map_err(|error| BridgeError::Transport(error.clone()))
}

/// A transport error without the URL it names (which holds the port).
fn without_url(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    if let Some(url) = error.url() {
        text = text.replace(url.as_str(), "the bridge");
    }
    text
}
