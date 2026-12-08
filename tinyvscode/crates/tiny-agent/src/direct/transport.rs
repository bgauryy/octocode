use super::{MAX_CONTEXT_BYTES, MAX_RESPONSE_BYTES, Request, State, Wire};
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
        Wire::AnthropicMessages => {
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

fn config(request: &Request) -> Result<String> {
    ensure!(
        request
            .messages
            .iter()
            .map(|m| m.parts().1.len())
            .sum::<usize>()
            <= MAX_CONTEXT_BYTES,
        "Conversation exceeds context byte limit"
    );
    body_config(
        request,
        &request.wire.body(&request.model, &request.messages),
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
    exchange(&body_config(request, body)?, shared)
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
    if matches!(wire, Wire::AnthropicMessages) {
        option(&mut config, "header", "anthropic-version: 2023-06-01");
    }
    if let Some(key) = secret {
        ensure!(
            !key.is_empty() && key.bytes().all(|c| c.is_ascii_graphic()),
            "Invalid credential"
        );
        let prefix = match wire {
            Wire::OpenAiChat => "Authorization: Bearer ",
            Wire::AnthropicMessages => "x-api-key: ",
            Wire::GeminiGenerateContent => "x-goog-api-key: ",
        };
        option(&mut config, "header", &format!("{prefix}{key}"));
    }
    Ok(config)
}

pub(super) fn send(request: &Request, shared: &Mutex<State>) -> Result<String> {
    let data = exchange(&config(request)?, shared)?;
    let text = request.wire.decode(&data)?;
    Ok(request
        .secret
        .as_ref()
        .map_or_else(|| text.clone(), |key| text.replace(key, "[redacted]")))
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
    ensure!(
        (200..300).contains(&status),
        "Provider returned HTTP {status}"
    );
    serde_json::from_slice(body).map_err(|_| anyhow!("Provider returned invalid JSON"))
}
