//! Chrome-Extension-style `host_permissions` matching and `SSRF` origin + IP blocking.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use anyhow::{Result, bail};

/// Validates a `host_permissions` pattern and rejects `SSRF` private/link-local targets.
pub fn validate_host_pattern(pattern: &str) -> Result<()> {
    if pattern == "*://*/*" {
        return Ok(());
    }
    let Some((scheme, rest)) = pattern.split_once("://") else {
        bail!(
            "invalid `host_permissions` pattern `{pattern}` (expected `https://<host>/<path>*` or `http://127.0.0.1:<port>/*`)"
        );
    };
    if scheme != "https" && scheme != "http" {
        bail!("unsupported scheme `{scheme}` in `host_permissions` pattern `{pattern}`");
    }
    let Some(slash_idx) = rest.find('/') else {
        bail!("`host_permissions` pattern `{pattern}` must include a `/` path prefix");
    };
    let host_port = &rest[..slash_idx];
    if host_port.is_empty() {
        bail!("empty host in `host_permissions` pattern `{pattern}`");
    }
    let host = split_host_port(host_port).0;
    let is_loopback = is_explicit_loopback_host(host);
    if scheme == "http" && !is_loopback {
        bail!("plain `http://` in `host_permissions` is restricted to loopback (`{pattern}`)");
    }
    if is_blocked_ssrf_host(host) && !is_loopback {
        bail!(
            "private or link-local address `{host}` in `host_permissions` is blocked against SSRF"
        );
    }
    Ok(())
}

pub fn is_explicit_loopback_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    )
}

pub fn split_host_port(host_port: &str) -> (&str, Option<u16>) {
    if let Some(rest) = host_port.strip_prefix('[')
        && let Some((ipv6, after)) = rest.split_once(']')
    {
        let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        return (&host_port[..ipv6.len() + 2], port);
    }
    if let Some((h, p)) = host_port.rsplit_once(':')
        && !p.is_empty()
        && p.bytes().all(|b| b.is_ascii_digit())
    {
        return (h, p.parse::<u16>().ok());
    }
    (host_port, None)
}

/// Returns `true` if `ip` is loopback, unspecified, private (`RFC1918` / `ULA`), link-local
/// (`169.254.0.0/16` `IMDS` / `fe80::/10`), `CGNAT`, multicast, reserved, or `IPv4`-mapped private.
pub fn is_blocked_ssrf_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => is_blocked_v6(v6),
    }
}

fn is_blocked_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_unspecified()
        || o[0] == 0
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || (o[0] & 0xf0) == 240
}

fn is_blocked_v6(v6: Ipv6Addr) -> bool {
    let seg = v6.segments();
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || (seg[0] & 0xffc0) == 0xfe80
        || (seg[0] & 0xfe00) == 0xfc00
        || seg[..6] == [0; 6]
        || (seg[0] == 0x0064 && seg[1] == 0xff9b)
        || (seg[0] == 0x2001 && seg[1] == 0x0db8)
}

/// Returns `true` if `host` is a private `LAN`, link-local, cloud-metadata, or unspecified `IPv4`/`IPv6` address.
pub fn is_blocked_ssrf_host(host: &str) -> bool {
    let h = host
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();
    if h.is_empty()
        || h == "metadata.google.internal"
        || h == "metadata"
        || h == "localhost"
        || h.ends_with(".localhost")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_blocked_ssrf_ip(ip);
    }
    // Reject non-standard integer / hex / octal IPv4 forms (e.g. `0x7f000001`, `2130706433`).
    if h.split('.').all(|part| {
        !part.is_empty()
            && (part.bytes().all(|b| b.is_ascii_digit())
                || part.strip_prefix("0x").is_some_and(|hex| {
                    !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
                }))
    }) {
        return true;
    }
    false
}

/// Checks whether a concrete request `url` is permitted by `host_permissions` and `SSRF` rules.
pub fn url_matches_host_permissions(url: &str, patterns: &[String]) -> Result<()> {
    let Some((scheme, rest)) = url.split_once("://") else {
        bail!("invalid URL `{url}`");
    };
    if scheme != "https" && scheme != "http" {
        bail!("unsupported URL scheme `{scheme}`");
    }
    let (host_port, path) = rest
        .find('/')
        .map_or((rest, "/"), |idx| (&rest[..idx], &rest[idx..]));
    if host_port.is_empty() || host_port.contains('@') {
        bail!("invalid authority in URL `{url}`");
    }
    let (host, port) = split_host_port(host_port);
    let is_loopback = is_explicit_loopback_host(host);

    if scheme == "http" && !is_loopback {
        bail!("plain HTTP request to `{host}` is forbidden; use HTTPS");
    }
    if is_blocked_ssrf_host(host) && !is_loopback {
        bail!("request to private/link-local host `{host}` is blocked against SSRF");
    }
    let matched = patterns
        .iter()
        .any(|pat| pattern_matches(pat, scheme, host, port, path, is_loopback));
    if !matched {
        bail!("host_not_allowed: `{url}` is not in approved `host_permissions`");
    }
    Ok(())
}

fn pattern_matches(
    pat: &str,
    scheme: &str,
    host: &str,
    port: Option<u16>,
    path: &str,
    is_loopback: bool,
) -> bool {
    if pat == "*://*/*" {
        return !is_loopback && scheme == "https";
    }
    let Some((p_scheme, p_rest)) = pat.split_once("://") else {
        return false;
    };
    if p_scheme != scheme {
        return false;
    }
    let Some(slash) = p_rest.find('/') else {
        return false;
    };
    let (p_host_port, p_path) = (&p_rest[..slash], &p_rest[slash..]);
    let (p_host, p_port) = split_host_port(p_host_port);
    if let Some(expected_port) = p_port
        && port != Some(expected_port)
    {
        return false;
    }
    let host_ok = if let Some(suffix) = p_host.strip_prefix("*.") {
        host.eq_ignore_ascii_case(suffix)
            || (host.len() > suffix.len()
                && host[host.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.')
    } else {
        host.eq_ignore_ascii_case(p_host)
    };
    host_ok && wildcard_match(p_path, path)
}

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if idx == parts.len() - 1 && !pattern.ends_with('*') {
            return text[pos..].ends_with(part);
        } else if let Some(found) = text[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    true
}
