use super::{MAX_CONTEXT_BYTES, MAX_RESPONSE_BYTES, Message, Request, State, Wire};
use anyhow::{Context, Result, anyhow, ensure};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use url::{Host, Url};

pub(super) fn base_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).map_err(|_| anyhow!("Invalid provider URL"))?;
    let local = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain("localhost")) => true,
        _ => false,
    };
    ensure!(
        url.scheme() == "https" || (url.scheme() == "http" && local),
        "Provider requires HTTPS or loopback HTTP"
    );
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Invalid provider URL components"
    );
    Ok(url)
}

fn endpoint(request: &Request) -> Result<Url> {
    let mut url = base_url(&request.base_url)?;
    ensure!(!request.model.is_empty(), "Provider model is required");
    let mut path = url
        .path_segments_mut()
        .map_err(|()| anyhow!("Invalid provider URL path"))?;
    path.pop_if_empty();
    match request.wire {
        Wire::OpenAiChat => {
            path.extend(["chat", "completions"]);
        }
        Wire::AnthropicMessages { .. } => {
            path.push("messages");
        }
        Wire::GeminiGenerateContent => {
            path.extend(["models", &format!("{}:generateContent", request.model)]);
        }
    }
    drop(path);
    Ok(url)
}

fn option(config: &mut String, name: &str, value: &str) {
    config.push_str(name);
    config.push_str(" = \"");
    for c in value.chars() {
        if matches!(c, '"' | '\\') {
            config.push('\\');
        }
        config.push(c);
    }
    config.push_str("\"\n");
}

fn config(request: &Request, instructions: &str) -> Result<String> {
    ensure!(
        request
            .messages
            .iter()
            .map(Message::context_bytes)
            .sum::<usize>()
            <= MAX_CONTEXT_BYTES,
        "Conversation exceeds context byte limit"
    );
    body_config(
        request,
        &request
            .wire
            .body_with_instructions(&request.model, &request.messages, instructions),
    )
}

fn body_config(request: &Request, payload: &serde_json::Value) -> Result<String> {
    let mut config = headers(request.wire, &endpoint(request)?, request.secret.as_deref())?;
    let data = payload.to_string();
    ensure!(
        data.len() <= MAX_CONTEXT_BYTES,
        "Encoded conversation exceeds context byte limit"
    );
    option(&mut config, "data-raw", &data);
    Ok(config)
}

pub(super) fn send_tool_step(
    request: &Request,
    body: &serde_json::Value,
    shared: &Mutex<State>,
) -> Result<serde_json::Value> {
    inference(request.wire, &body_config(request, body)?, shared)
}

pub(super) fn headers(wire: Wire, url: &Url, secret: Option<&str>) -> Result<String> {
    let mut config = String::new();
    option(&mut config, "url", url.as_str());
    let loopback = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain("localhost")) => true,
        _ => false,
    };
    if loopback {
        option(&mut config, "noproxy", "*");
    }
    option(&mut config, "header", "Content-Type: application/json");
    if matches!(wire, Wire::AnthropicMessages { .. }) {
        option(&mut config, "header", "anthropic-version: 2023-06-01");
    }
    if let Some(key) = secret {
        ensure!(
            !key.is_empty() && key.bytes().all(|c| c.is_ascii_graphic()),
            "Invalid credential"
        );
        let prefix = match wire {
            Wire::OpenAiChat => "Authorization: Bearer ",
            Wire::AnthropicMessages { .. } => "x-api-key: ",
            Wire::GeminiGenerateContent => "x-goog-api-key: ",
        };
        option(&mut config, "header", &format!("{prefix}{key}"));
    }
    Ok(config)
}

pub(super) fn send(request: &Request, shared: &Mutex<State>) -> Result<String> {
    send_with_instructions(request, shared, super::instructions::AGENT)
}

pub(super) fn send_with_instructions(
    request: &Request,
    shared: &Mutex<State>,
    instructions: &str,
) -> Result<String> {
    let data = inference(request.wire, &config(request, instructions)?, shared)?;
    ensure!(
        request.wire.batch(&data, 0)?.is_none(),
        "A text-only request returned an unexpected tool call"
    );
    let text = request.wire.decode(&data)?;
    Ok(request
        .secret
        .as_ref()
        .map_or_else(|| text.clone(), |key| text.replace(key, "[redacted]")))
}

#[derive(Debug)]
struct HttpStatus(u16);

impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Provider returned HTTP {}", self.0)
    }
}

impl std::error::Error for HttpStatus {}

// Retry one explicitly rejected inference. Never replay tool execution or an ambiguous disconnect.
fn inference(wire: Wire, config: &str, shared: &Mutex<State>) -> Result<serde_json::Value> {
    let response = match exchange(config, shared) {
        Err(err)
            if matches!(
                err.downcast_ref::<HttpStatus>(),
                Some(HttpStatus(429 | 503))
            ) =>
        {
            std::thread::sleep(std::time::Duration::from_millis(250));
            exchange(config, shared)
        }
        result => result,
    }?;
    shared
        .lock()
        .expect("turn state mutex")
        .cache
        .observe(wire, &response);
    Ok(response)
}

pub(super) fn exchange(config: &str, shared: &Mutex<State>) -> Result<serde_json::Value> {
    super::binding::authorize(shared)?;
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
        "--globoff",
        "--proto",
        "=http,https",
        "--max-time",
        "300",
        "--write-out",
        "%{http_code}",
        "--config",
        "-",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .context("Could not start curl for provider request")?;
    let mut input = child.stdin.take().expect("piped provider input");
    let output = child.stdout.take().expect("piped provider output");
    state.child = Some(child);
    drop(state);
    let result = (|| -> Result<Vec<u8>> {
        input
            .write_all(config.as_bytes())
            .context("Cannot write provider request")?;
        drop(input);
        let mut data = Vec::new();
        output
            .take((MAX_RESPONSE_BYTES + 4) as u64)
            .read_to_end(&mut data)
            .context("Cannot read provider response")?;
        ensure!(
            data.len() <= MAX_RESPONSE_BYTES + 3,
            "Provider response exceeds byte limit"
        );
        Ok(data)
    })();
    let mut state = shared.lock().expect("turn state mutex");
    let mut child = state.child.take().expect("turn owns its child");
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    ensure!(!state.cancelled, "Turn cancelled");
    drop(state);
    let data = result?;
    ensure!(status.success(), "Provider connection failed");
    let (body, status) = data
        .split_at_checked(data.len().saturating_sub(3))
        .context("Invalid provider status")?;
    let status = std::str::from_utf8(status)
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .context("Invalid provider status")?;
    if !(200..300).contains(&status) {
        return Err(HttpStatus(status).into());
    }
    serde_json::from_slice(body).map_err(|_| anyhow!("Provider returned invalid JSON"))
}
