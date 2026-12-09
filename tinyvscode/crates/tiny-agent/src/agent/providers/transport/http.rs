//! Curl's body pipe. Inspect status and content type before delivering any bytes to chat.
use crate::direct::{MAX_RESPONSE_BYTES, State, binding};
use anyhow::{Context, Result, anyhow, ensure};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Debug)]
pub(super) struct HttpStatus {
    pub status: u16,
    pub stream_unsupported: bool,
    pub cache_param_unsupported: bool,
}
impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Provider returned HTTP {}", self.status)
    }
}
impl std::error::Error for HttpStatus {}

pub(super) fn json(input: impl Read) -> Result<Value> {
    serde_json::from_reader(input).map_err(|_| anyhow!("Provider returned invalid JSON"))
}

pub(super) fn exchange<T>(
    config: &str,
    shared: &Mutex<State>,
    decode: impl FnOnce(&mut dyn BufRead, bool) -> Result<T>,
) -> Result<T> {
    binding::authorize(shared)?;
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
        let (status, event_stream) =
            headers(&mut (&mut wire).take((MAX_RESPONSE_BYTES + 1) as u64))?;
        let mut reader = wire.take((MAX_RESPONSE_BYTES + 1) as u64);
        if !(200..300).contains(&status) {
            let err_body = matches!(status, 400 | 422)
                .then(|| json(&mut reader).ok())
                .flatten();
            let stream_unsupported = err_body.as_ref().is_some_and(rejected_stream);
            let cache_param_unsupported = err_body.as_ref().is_some_and(rejected_cache_param);
            return Err(HttpStatus {
                status,
                stream_unsupported,
                cache_param_unsupported,
            }
            .into());
        }
        let response = decode(&mut reader, event_stream);
        ensure!(reader.limit() > 0, "Provider response exceeds byte limit");
        response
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

fn headers(reader: &mut impl BufRead) -> Result<(u16, bool)> {
    let mut line = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        ensure!(line.starts_with("HTTP/"), "Invalid provider status");
        let status: u16 = line
            .split_ascii_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .context("Invalid provider status")?;
        let mut sse = false;
        loop {
            line.clear();
            ensure!(
                reader.read_line(&mut line)? > 0,
                "Incomplete provider headers"
            );
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-type")
            {
                sse = value
                    .split(';')
                    .next()
                    .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/event-stream"));
            }
        }
        if !(100..200).contains(&status) {
            return Ok((status, sse));
        }
    }
}

fn rejected_stream(body: &Value) -> bool {
    rejected_field(body, &["stream", "stream_options"])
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
