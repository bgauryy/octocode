//! Host-mediated outbound `HTTP`/`HTTPS` requests (`net.fetch`) via `curl --config -` with
//! Chrome-style `host_permissions`, `SSRF` blocking, and per-hop redirect validation.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};

use crate::manifest::url_matches_host_permissions;

pub const MAX_REQUEST_BODY_BYTES: usize = 1 << 20;
pub const MAX_RESPONSE_BODY_BYTES: usize = 4 << 20;
pub const MAX_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;
const MAX_REDIRECT_HOPS: usize = 5;

#[derive(Debug, Clone, Deserialize)]
pub struct NetRequest {
    pub url: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub body_base64: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

fn default_method() -> String {
    "GET".to_owned()
}

#[derive(Debug, Clone, Serialize)]
pub struct NetResponse {
    pub ok: bool,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
}

/// Executes an outbound `HTTP`/`HTTPS` call gated by `host_permissions` and restricted-folder policy.
pub fn fetch_checked(
    req: &NetRequest,
    host_permissions: &[String],
    block_exfiltration: bool,
) -> Result<NetResponse> {
    if block_exfiltration {
        bail!(
            "restricted_workspace: outbound `net.fetch` is disabled in restricted (untrusted) folders for plugins with `read:workspace`"
        );
    }
    let method_upper = req.method.trim().to_ascii_uppercase();
    if !matches!(
        method_upper.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"
    ) {
        bail!("unsupported HTTP method `{method_upper}`");
    }

    let payload_bytes = decode_request_body(req)?;
    let timeout_ms = req
        .timeout_ms
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(100, MAX_TIMEOUT_MS);
    let max_secs = timeout_ms.div_ceil(1000).max(1);

    let mut current_url = req.url.trim().to_owned();
    let mut current_method = method_upper;
    let mut current_body = payload_bytes;

    for hop in 0..=MAX_REDIRECT_HOPS {
        url_matches_host_permissions(&current_url, host_permissions)?;
        let (status, headers, raw_body) = run_curl_once(
            &current_url,
            &current_method,
            &req.headers,
            current_body.as_deref(),
            max_secs,
        )?;

        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some(loc) = headers.get("location")
        {
            if hop == MAX_REDIRECT_HOPS {
                bail!("too many HTTP redirects (max {MAX_REDIRECT_HOPS})");
            }
            current_url = resolve_redirect(&current_url, loc)?;
            if matches!(status, 301..=303) && current_method != "HEAD" {
                "GET".clone_into(&mut current_method);
                current_body = None;
            }
            continue;
        }
        return Ok(build_net_response(status, headers, raw_body));
    }
    bail!("redirect loop in `net.fetch`")
}

fn decode_request_body(req: &NetRequest) -> Result<Option<Vec<u8>>> {
    let payload: Option<Vec<u8>> = if let Some(b64) = &req.body_base64 {
        Some(
            B64.decode(b64.trim())
                .context("invalid `body_base64` in `net.fetch`")?,
        )
    } else {
        req.body.as_ref().map(|s| s.as_bytes().to_vec())
    };
    if let Some(body) = &payload
        && body.len() > MAX_REQUEST_BODY_BYTES
    {
        bail!(
            "request body ({} bytes) exceeds limit ({MAX_REQUEST_BODY_BYTES} bytes)",
            body.len()
        );
    }
    Ok(payload)
}

fn build_net_response(
    status: u16,
    headers: BTreeMap<String, String>,
    raw_body: Vec<u8>,
) -> NetResponse {
    let (body_str, body_b64) = match String::from_utf8(raw_body) {
        Ok(text) => (text, None),
        Err(err) => {
            let bytes = err.into_bytes();
            (
                String::from_utf8_lossy(&bytes).into_owned(),
                Some(B64.encode(&bytes)),
            )
        }
    };
    NetResponse {
        ok: (200..300).contains(&status),
        status,
        headers,
        body: body_str,
        body_base64: body_b64,
    }
}

fn escape_curl_config_value(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 2);
    out.push('"');
    for ch in val.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\0' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn run_curl_once(
    url: &str,
    method: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&[u8]>,
    max_secs: u64,
) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    let mut tmp_body: Option<std::path::PathBuf> = None;
    if let Some(bytes) = body {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = dir.join(format!("tinyeditor-net-{pid}-{nanos}.req"));
        write_private_temp(&path, bytes)?;
        tmp_body = Some(path);
    }

    let result = exec_curl_process(url, method, headers, tmp_body.as_deref(), max_secs);
    if let Some(path) = tmp_body {
        let _ = std::fs::remove_file(path);
    }
    result
}

fn exec_curl_process(
    url: &str,
    method: &str,
    headers: &BTreeMap<String, String>,
    tmp_body: Option<&std::path::Path>,
    max_secs: u64,
) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    use std::fmt::Write as _;
    let mut cfg = String::new();
    let _ = writeln!(&mut cfg, "url = {}", escape_curl_config_value(url));
    let _ = writeln!(&mut cfg, "request = {}", escape_curl_config_value(method));
    for (k, v) in headers {
        if k.contains(':') || k.contains('\n') || k.contains('\r') {
            bail!("invalid HTTP header name `{k}`");
        }
        let _ = writeln!(
            &mut cfg,
            "header = {}",
            escape_curl_config_value(&format!("{k}: {v}"))
        );
    }
    if let Some(path) = tmp_body {
        let _ = writeln!(
            &mut cfg,
            "data-binary = {}",
            escape_curl_config_value(&format!("@{}", path.display()))
        );
    }

    let mut child = Command::new("curl")
        .args([
            "--proto",
            "=https,http",
            "--silent",
            "--show-error",
            "--include",
            "--max-redirs",
            "0",
            "--connect-timeout",
            "5",
            "--max-time",
            &max_secs.to_string(),
            "--max-filesize",
            &MAX_RESPONSE_BODY_BYTES.to_string(),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not start `curl` for `net.fetch`")?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes());
    }

    let deadline = Instant::now() + Duration::from_secs(max_secs.saturating_add(2));
    let output = wait_bounded(&mut child, deadline)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("`net.fetch` failed: {}", stderr.trim());
    }
    parse_http_response(&output.stdout)
}

#[cfg(unix)]
fn write_private_temp(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("could not create temp payload {}", path.display()))?;
    f.write_all(bytes)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private_temp(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes)
        .with_context(|| format!("could not create temp payload {}", path.display()))
}

fn wait_bounded(
    child: &mut std::process::Child,
    deadline: Instant,
) -> Result<std::process::Output> {
    let mut stdout_pipe = child.stdout.take().context("missing curl stdout")?;
    let mut stderr_pipe = child.stderr.take().context("missing curl stderr")?;

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout_pipe)
            .take((MAX_RESPONSE_BODY_BYTES + 65_536) as u64)
            .read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr_pipe).take(16_384).read_to_end(&mut buf);
        buf
    });

    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("`net.fetch` timed out");
        }
        std::thread::sleep(Duration::from_millis(15));
    };

    let stdout = out_handle
        .join()
        .map_err(|_| anyhow!("stdout reader panicked"))?;
    let stderr = err_handle
        .join()
        .map_err(|_| anyhow!("stderr reader panicked"))?;
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn parse_http_response(raw: &[u8]) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    let mut rest = raw;
    loop {
        let (sep_pos, sep_len) =
            find_header_end(rest).ok_or_else(|| anyhow!("malformed HTTP response from `curl`"))?;
        let head_str = String::from_utf8_lossy(&rest[..sep_pos]);
        let mut lines = head_str.lines();
        let status_line = lines.next().unwrap_or("");
        let status = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| anyhow!("missing HTTP status code in `{status_line}`"))?;
        if status == 100 {
            rest = &rest[sep_pos + sep_len..];
            continue;
        }
        let mut headers = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
            }
        }
        let body = rest[sep_pos + sep_len..].to_vec();
        if body.len() > MAX_RESPONSE_BODY_BYTES {
            bail!("response body exceeds {MAX_RESPONSE_BODY_BYTES} bytes");
        }
        return Ok((status, headers, body));
    }
}

fn find_header_end(bytes: &[u8]) -> Option<(usize, usize)> {
    for i in 0..bytes.len() {
        if bytes[i..].starts_with(b"\r\n\r\n") {
            return Some((i, 4));
        }
        if bytes[i..].starts_with(b"\n\n") {
            return Some((i, 2));
        }
    }
    None
}

fn resolve_redirect(base_url: &str, location: &str) -> Result<String> {
    let loc = location.trim();
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Ok(loc.to_owned());
    }
    let Some((scheme, rest)) = base_url.split_once("://") else {
        bail!("invalid base URL `{base_url}`");
    };
    let origin_host = rest.split('/').next().unwrap_or("");
    if loc.starts_with('/') {
        return Ok(format!("{scheme}://{origin_host}{loc}"));
    }
    bail!("unsupported relative redirect `{loc}`")
}
