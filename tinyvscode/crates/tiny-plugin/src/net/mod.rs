//! Host-mediated outbound `HTTP`/`HTTPS` requests (`net.fetch`) via `curl --config -` with
//! Chrome-style `host_permissions`, per-hop `DNS` resolution + `--connect-to` pinning against
//! `SSRF` rebinding, private `0700` scratch confinement, and process-group cancellation.

mod exec;

use std::collections::BTreeMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};

use crate::manifest::{
    is_blocked_ssrf_ip, is_explicit_loopback_host, split_host_port, url_matches_host_permissions,
};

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
    fetch_checked_in(req, host_permissions, block_exfiltration, None, None)
}

/// Executes an outbound `HTTP`/`HTTPS` call using `scratch_dir` (`0700` mode) for any temporary
/// request body and aborting the `curl` process group when `cancel` becomes `true`.
pub fn fetch_checked_in(
    req: &NetRequest,
    host_permissions: &[String],
    block_exfiltration: bool,
    scratch_dir: Option<&Path>,
    cancel: Option<&AtomicBool>,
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
        let connect_to = resolve_and_pin_url(&current_url)?;
        let (status, headers, raw_body) = exec::run_curl_once(
            &exec::HopSpec {
                url: &current_url,
                connect_to: &connect_to,
                method: &current_method,
                headers: &req.headers,
                body: current_body.as_deref(),
                max_secs,
                scratch_dir,
            },
            cancel,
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

/// Resolves `url`'s authority before launching `curl`, rejects every private/link-local/metadata
/// `IP` unless `url` explicitly targets loopback, and returns `curl`'s `--connect-to` pin string.
pub(crate) fn resolve_and_pin_url(url: &str) -> Result<String> {
    let Some((scheme, rest)) = url.split_once("://") else {
        bail!("invalid URL `{url}`");
    };
    let host_port = rest.split('/').next().unwrap_or("");
    let (host, explicit_port) = split_host_port(host_port);
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = explicit_port.unwrap_or(default_port);
    let is_loopback = is_explicit_loopback_host(host);
    let lookup_host = host.trim_matches(|c| c == '[' || c == ']');

    let resolved: Vec<IpAddr> = (lookup_host, port)
        .to_socket_addrs()
        .with_context(|| format!("could not resolve host `{host}`"))?
        .map(|sa| sa.ip())
        .collect();
    if resolved.is_empty() {
        bail!("DNS resolution returned no addresses for `{host}`");
    }

    for ip in &resolved {
        let canonical = ip.to_canonical();
        if is_loopback {
            if !canonical.is_loopback() {
                bail!(
                    "loopback host `{host}` resolved to non-loopback address `{ip}` (blocked against SSRF)"
                );
            }
        } else if is_blocked_ssrf_ip(*ip) {
            bail!(
                "host `{host}` resolved to private/link-local address `{ip}` (blocked against DNS-rebinding SSRF)"
            );
        }
    }

    let pinned_ip = match resolved[0] {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    Ok(format!("{host}:{port}:{pinned_ip}:{port}"))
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

pub(super) fn parse_http_response(raw: &[u8]) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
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
