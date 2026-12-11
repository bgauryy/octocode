//! Curl's body pipe. Inspect status, provider telemetry headers, and content type before delivering bytes.
use crate::direct::{MAX_RESPONSE_BYTES, State, binding};
use crate::usage::ProviderRateLimit;
use anyhow::{Context, Result, anyhow, ensure};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent provider error facts can coexist in one response"
)]
#[derive(Debug, Default)]
pub(in crate::agent::providers) struct HttpStatus {
    pub status: u16,
    /// The provider's `x-should-retry` answer, when it gives one.
    pub should_retry: Option<bool>,
    /// The account's balance or quota is spent: repeating the request fails the same way.
    pub out_of_credit: bool,
    pub stream_unsupported: bool,
    pub cache_param_unsupported: bool,
    /// The provider refused a reasoning field (`reasoning_effort`, `output_config.effort`,
    /// Gemini `thinkingConfig`) that this model or server does not take.
    pub reasoning_param_unsupported: bool,
    /// The provider refused the request because the conversation exceeds its context window.
    pub context_overflow: bool,
    pub retry_after_ms: Option<u64>,
    /// The provider's own error message (control characters removed, bounded), so a failed
    /// turn says why. Credentials are redacted by the caller that knows them.
    pub detail: Option<String>,
}

const MAX_DETAIL_CHARS: usize = 300;

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.status == 0 {
            // Curl ended before a status line: refused, unreachable or timed out.
            return f
                .write_str("No response from the provider: check its base URL and the network");
        }
        write!(f, "Provider returned HTTP {}", self.status)?;
        match &self.detail {
            Some(detail) => write!(f, ": {detail}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for HttpStatus {}

#[derive(Default)]
struct WireHeaders {
    status: u16,
    sse: bool,
    retry_after_ms: Option<u64>,
    should_retry: Option<bool>,
    rate_limit: ProviderRateLimit,
}

pub(super) fn json(input: impl Read) -> Result<Value> {
    serde_json::from_reader(input).map_err(|_| anyhow!("Provider returned invalid JSON"))
}

pub(super) fn exchange<T>(
    config: &str,
    shared: &Mutex<State>,
    decode: impl FnOnce(&mut dyn BufRead, bool) -> Result<T>,
) -> Result<(T, u64, ProviderRateLimit)> {
    binding::authorize(shared)?;
    let started = Instant::now();
    let mut state = shared.lock().expect("turn state mutex");
    ensure!(!state.cancelled, "Turn cancelled");
    #[cfg(windows)]
    let curl = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
    )
    .join(r"System32\curl.exe");
    #[cfg(not(windows))]
    let curl = std::path::Path::new("/usr/bin/curl");
    let mut cmd = Command::new(curl);
    crate::child_env::baseline(&mut cmd);
    cmd.args([
        "-q",
        "--silent",
        "--no-buffer",
        "--include",
        "--suppress-connect-headers",
        "--globoff",
        "--proto",
        "=http,https",
        "--max-time",
        "300",
        "--config",
        "-",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .context("Could not start curl for provider request")?;
    let mut stdin = child.stdin.take().expect("piped provider input");
    let stdout = child.stdout.take().expect("piped provider output");
    state.child = Some(child);
    drop(state);
    let result = (|| {
        stdin
            .write_all(config.as_bytes())
            .context("Cannot write provider request")?;
        drop(stdin);
        let mut wire = BufReader::new(stdout);
        let hdrs = headers(&mut (&mut wire).take((MAX_RESPONSE_BYTES + 1) as u64))?;
        let mut reader = wire.take((MAX_RESPONSE_BYTES + 1) as u64);
        if !(200..300).contains(&hdrs.status) {
            let err_body = json(&mut reader).ok();
            let refusal = matches!(hdrs.status, 400 | 422)
                .then_some(err_body.as_ref())
                .flatten();
            return Err(HttpStatus {
                status: hdrs.status,
                stream_unsupported: refusal.is_some_and(rejected_stream),
                cache_param_unsupported: refusal.is_some_and(rejected_cache_param),
                reasoning_param_unsupported: refusal.is_some_and(rejected_reasoning_param),
                context_overflow: hdrs.status == 413
                    || (matches!(hdrs.status, 400 | 422) && refusal.is_some_and(rejected_context)),
                retry_after_ms: hdrs.retry_after_ms,
                should_retry: hdrs.should_retry,
                out_of_credit: err_body.as_ref().is_some_and(spent_credit),
                detail: err_body.as_ref().and_then(error_detail),
            }
            .into());
        }
        let response = decode(&mut reader, hdrs.sse)?;
        ensure!(reader.limit() > 0, "Provider response exceeds byte limit");
        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        Ok((response, elapsed_ms, hdrs.rate_limit))
    })();
    let mut state = shared.lock().expect("turn state mutex");
    let mut child = state.child.take().expect("turn owns its child");
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    ensure!(!state.cancelled, "Turn cancelled");
    if result.is_ok() {
        ensure!(status.success(), "Provider connection failed");
    }
    result
}

fn headers(reader: &mut impl BufRead) -> Result<WireHeaders> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(HttpStatus::default().into());
        }
        ensure!(line.starts_with("HTTP/"), "Invalid provider status");
        let status: u16 = line
            .split_ascii_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .context("Invalid provider status")?;
        let mut out = WireHeaders {
            status,
            ..WireHeaders::default()
        };
        loop {
            line.clear();
            ensure!(
                reader.read_line(&mut line)? > 0,
                "Incomplete provider headers"
            );
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                record_header(&mut out, name.trim(), value.trim());
            }
        }
        if !(100..200).contains(&status) {
            return Ok(out);
        }
    }
}

fn record_header(out: &mut WireHeaders, name: &str, val: &str) {
    if name.eq_ignore_ascii_case("content-type") {
        out.sse = val
            .split(';')
            .next()
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"));
    } else if name.eq_ignore_ascii_case("retry-after-ms") {
        out.retry_after_ms = val.parse::<u64>().ok();
    } else if name.eq_ignore_ascii_case("x-should-retry") {
        out.should_retry = match val.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
    } else if name.eq_ignore_ascii_case("retry-after") {
        out.retry_after_ms = val.parse::<u64>().ok().map(|s| s.saturating_mul(1_000));
    } else if name.eq_ignore_ascii_case("x-ratelimit-remaining-requests")
        || name.eq_ignore_ascii_case("anthropic-ratelimit-requests-remaining")
    {
        out.rate_limit.requests_remaining = val.parse::<u64>().ok();
    } else if name.eq_ignore_ascii_case("x-ratelimit-remaining-tokens")
        || name.eq_ignore_ascii_case("anthropic-ratelimit-tokens-remaining")
    {
        out.rate_limit.tokens_remaining = val.parse::<u64>().ok();
    } else if (name.eq_ignore_ascii_case("request-id")
        || name.eq_ignore_ascii_case("x-request-id")
        || name.eq_ignore_ascii_case("anthropic-request-id"))
        && out.rate_limit.request_id.is_none()
        && !val.is_empty()
        && val.len() <= 128
        && val.bytes().all(|b| b.is_ascii_graphic())
    {
        out.rate_limit.request_id = Some(val.to_owned());
    }
}

fn error_message(body: &Value) -> Option<&str> {
    let e = &body["error"];
    e["message"]
        .as_str()
        .or_else(|| e.as_str())
        .or_else(|| body["message"].as_str())
}

fn error_detail(body: &Value) -> Option<String> {
    let detail: String = error_message(body)?
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DETAIL_CHARS)
        .collect();
    let detail = detail.trim();
    (!detail.is_empty()).then(|| detail.to_owned())
}

/// Context-window refusals: Anthropic `prompt is too long`, `OpenAI` `context_length_exceeded`,
/// Gemini `exceeds the maximum number of tokens`.
fn rejected_context(body: &Value) -> bool {
    if body["error"]["code"] == "context_length_exceeded" {
        return true;
    }
    let msg = error_message(body).unwrap_or_default().to_ascii_lowercase();
    [
        "prompt is too long",
        "context_length_exceeded",
        "maximum context length",
        "context window",
        "exceeds the maximum number of tokens",
        "input token count",
        "too many tokens",
    ]
    .iter()
    .any(|s| msg.contains(s))
}

fn rejected_stream(body: &Value) -> bool {
    rejected_field(body, &["stream", "stream_options"])
}

/// A refusal that repeats until someone pays: `OpenAI` `insufficient_quota`,
/// `credit_balance_exhausted` or a spend limit, Anthropic's `billing_error`.
fn spent_credit(body: &Value) -> bool {
    let error = &body["error"];
    let code = error["code"].as_str().unwrap_or_default();
    matches!(code, "insufficient_quota" | "credit_balance_exhausted")
        || code.ends_with("spend_limit_exceeded")
        || error["type"] == "billing_error"
}

fn rejected_cache_param(body: &Value) -> bool {
    rejected_field(
        body,
        &[
            "prompt_cache_retention",
            "prompt_cache_options",
            "prompt_cache_key",
            "cache_control",
        ],
    )
}

/// `OpenAI`-compatible servers without `reasoning_effort`, Anthropic models without `effort`,
/// Gemini models that refuse a `thinkingConfig` (`thinking_level`, `thinking_budget`), and
/// Responses refusing `reasoning.*` or the encrypted reasoning it was asked to `include` (named
/// only by `param`: "include" is too common a word to find in a message).
fn rejected_reasoning_param(body: &Value) -> bool {
    body["error"]["param"] == "include"
        || rejected_field(
            body,
            &[
                "reasoning_effort",
                "output_config",
                "effort",
                "thinking",
                "reasoning",
            ],
        )
}

fn rejected_field(body: &Value, fields: &[&str]) -> bool {
    let e = &body["error"];
    let param = e["param"].as_str().unwrap_or_default();
    if !param.is_empty()
        && fields
            .iter()
            .any(|f| param == *f || param.starts_with(&format!("{f}.")))
    {
        return true;
    }
    let msg = e["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    fields.iter().any(|f| msg.contains(f))
        && (matches!(
            e["code"].as_str(),
            Some("unsupported_parameter" | "unknown_parameter" | "invalid_value")
        ) || [
            "not support",
            "unsupported",
            "unknown parameter",
            "unrecognized",
            "compatible only",
            "extra inputs are not permitted",
        ]
        .iter()
        .any(|s| msg.contains(s)))
}
