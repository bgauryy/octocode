//! Shared UI-free codecs, URL/URI validators, CSP HTML form helpers, SHA-256 digests, and TOML parsing.

use std::io::{Cursor, Read as _};

use anyhow::{Result, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

pub use toml::{Table as TomlTable, Value as TomlValue};

/// Content-Security-Policy injected into every plugin local HTML form (`ui.open_form`).
pub const PLUGIN_FORM_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:;";

/// Compact elapsed-time label shared by the timeline and session browser.
pub fn age_label(secs: u128) -> String {
    if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

/// Splits what was typed into "go to file" into the file part and a line number: `app.rs:120`
/// asks for line 120 of the file matching `app.rs`.
pub fn split_line(typed: &str) -> (&str, Option<u32>) {
    match typed.rsplit_once(':') {
        Some((file, line)) if !file.is_empty() => match line.trim().parse() {
            Ok(line) => (file, Some(line)),
            Err(_) => (typed, None),
        },
        _ => (typed, None),
    }
}

/// Lowercase hexadecimal SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Parses a TOML document into `T`.
pub fn parse_toml<T: DeserializeOwned>(text: &str) -> Result<T> {
    toml::from_str(text).map_err(|err| anyhow::anyhow!("{err}"))
}

/// Deserializes `T` from a [`TomlTable`].
pub fn deserialize_toml_table<T: DeserializeOwned>(table: TomlTable) -> Result<T> {
    T::deserialize(TomlValue::Table(table)).map_err(|err| anyhow::anyhow!("{err}"))
}

/// Bounded zlib inflater returning `None` on malformed streams or payloads exceeding `max_bytes`.
#[cold]
pub fn decompress_zlib_bounded(data: &[u8], max_bytes: usize) -> Option<Vec<u8>> {
    let decoder = flate2::read::ZlibDecoder::new(Cursor::new(data));
    let mut limited = decoder.take((max_bytes + 1) as u64);
    let mut out = Vec::with_capacity(data.len().saturating_mul(2).min(max_bytes).min(64 << 10));
    limited.read_to_end(&mut out).ok()?;
    (out.len() <= max_bytes).then_some(out)
}

/// RGBA8 pixels (`width` × `height`, row by row) as a PNG: unfiltered rows in one zlib
/// stream. It reuses the deflate the window already carries, so a pasted image needs no
/// second image encoder.
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write as _;
    let row = usize::try_from(width)? * 4;
    ensure!(
        width > 0 && height > 0 && rgba.len() == row * usize::try_from(height)?,
        "the image's pixels do not match its size"
    );
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    for line in rgba.chunks_exact(row) {
        zlib.write_all(&[0])?;
        zlib.write_all(line)?;
    }
    let data = zlib.finish()?;
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    // Eight bits a channel, RGBA, deflate, no filter method beyond the default, no interlace.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, body) in [(b"IHDR", header.as_slice()), (b"IDAT", &data), (b"IEND", &[])] {
        png.extend_from_slice(&u32::try_from(body.len())?.to_be_bytes());
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(body);
        png.extend_from_slice(kind);
        png.extend_from_slice(body);
        png.extend_from_slice(&crc.sum().to_be_bytes());
    }
    Ok(png)
}

/// Encodes `bytes` as standard padded Base64.
#[must_use]
pub fn encode_base64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Bounded Base64 (standard + URL-safe, indifferent padding) decoder rejecting oversized inputs before allocating.
pub fn decode_base64_bounded(
    input: &[u8],
    max_decoded_bytes: usize,
) -> Result<Vec<u8>, &'static str> {
    use base64::Engine as _;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

    const ENGINE: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );

    let max_encoded = (max_decoded_bytes / 3 + 2) * 4;
    // Zero-copy fast path when input has no whitespace and no URL-safe `-`/`_` bytes.
    if !input
        .iter()
        .any(|&b| b.is_ascii_whitespace() || b == b'-' || b == b'_')
    {
        if input.len() > max_encoded {
            return Err("exceeds maximum decoded byte size");
        }
        let decoded = ENGINE.decode(input).map_err(|_| "invalid base64 payload")?;
        if decoded.len() > max_decoded_bytes {
            return Err("exceeds maximum decoded byte size");
        }
        return Ok(decoded);
    }

    let mut normalized = Vec::with_capacity(input.len().min(max_encoded + 4));
    for &b in input {
        if b.is_ascii_whitespace() {
            continue;
        }
        if normalized.len() >= max_encoded {
            return Err("exceeds maximum decoded byte size");
        }
        normalized.push(match b {
            b'-' => b'+',
            b'_' => b'/',
            other => other,
        });
    }
    let decoded = ENGINE
        .decode(&normalized)
        .map_err(|_| "invalid base64 payload")?;
    if decoded.len() > max_decoded_bytes {
        return Err("exceeds maximum decoded byte size");
    }
    Ok(decoded)
}

/// Strict UTF-8 percent-decoding of a URL path segment.
pub fn percent_decode_utf8(input: &str) -> Result<String> {
    Ok(percent_encoding::percent_decode_str(input)
        .decode_utf8()?
        .into_owned())
}

/// Returns `true` when `href` parses as a valid URL with a non-empty host.
pub fn has_valid_url_host(href: &str) -> bool {
    url::Url::parse(href)
        .ok()
        .is_some_and(|u| u.host().is_some())
}

/// Validates an `http`/`https` link without embedded credentials and returns its normalized URL string.
pub fn validate_web_href(href: &str) -> Result<String> {
    let parsed = url::Url::parse(href)?;
    ensure!(
        parsed.host().is_some() && parsed.username().is_empty() && parsed.password().is_none(),
        "Invalid web address"
    );
    Ok(parsed.into())
}

/// Wraps a plugin's local `pages/*.html` markup with [`PLUGIN_FORM_CSP`].
pub fn wrap_plugin_form_html(raw_html: &str) -> String {
    let meta =
        format!(r#"<meta http-equiv="Content-Security-Policy" content="{PLUGIN_FORM_CSP}">"#);
    if let Some(head_idx) = raw_html
        .as_bytes()
        .windows(6)
        .position(|w| w.eq_ignore_ascii_case(b"<head>"))
    {
        let insert_at = head_idx + "<head>".len();
        let mut out = String::with_capacity(raw_html.len() + meta.len() + 2);
        out.push_str(&raw_html[..insert_at]);
        out.push_str(&meta);
        out.push_str(&raw_html[insert_at..]);
        out
    } else {
        format!("<!doctype html><html><head>{meta}</head><body>{raw_html}</body></html>")
    }
}

/// Parses a `tinyplugin://submit?...` navigation URL into `(form_id, values_map)`.
pub fn parse_form_submission(url: &str) -> Option<(String, Map<String, Value>)> {
    let rest = url
        .strip_prefix("tinyplugin://submit")
        .or_else(|| url.strip_prefix("tinyplugin:submit"))?;
    let query = rest
        .trim_start_matches('/')
        .strip_prefix('?')
        .unwrap_or_default();
    let mut form_id = String::from("default");
    let mut fields = Map::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (raw_k, raw_v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_form(raw_k);
        let val = percent_decode_form(raw_v);
        if key.is_empty() {
            continue;
        }
        if key == "_form" || (key == "form" && !fields.contains_key("form")) {
            form_id.clone_from(&val);
        }
        match fields.get_mut(&key) {
            None => {
                fields.insert(key, Value::String(val));
            }
            Some(Value::Array(items)) => items.push(Value::String(val)),
            Some(existing) => {
                let first = existing.take();
                *existing = Value::Array(vec![first, Value::String(val)]);
            }
        }
    }
    Some((form_id, fields))
}

fn percent_decode_form(input: &str) -> String {
    if input.contains('+') {
        let spaced = input.replace('+', " ");
        percent_encoding::percent_decode_str(&spaced)
            .decode_utf8_lossy()
            .into_owned()
    } else {
        percent_encoding::percent_decode_str(input)
            .decode_utf8_lossy()
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_line_extracts_trailing_line_number_only_when_valid() {
        assert_eq!(split_line("app.rs:120"), ("app.rs", Some(120)));
        assert_eq!(split_line("app.rs"), ("app.rs", None));
        assert_eq!(split_line("C:name"), ("C:name", None));
        assert_eq!(split_line(":12"), (":12", None));
    }

    #[test]
    fn fast_and_urlsafe_base64_sha256_and_csp_head_work_zero_copy() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(decode_base64_bounded(b"aGVsbG8=", 16).unwrap(), b"hello");
        assert_eq!(
            decode_base64_bounded(b" _-8 \n", 16).unwrap(),
            &[0xff, 0xef]
        );
        assert!(decode_base64_bounded(b"aGVsbG8=", 4).is_err());

        let wrapped = wrap_plugin_form_html("<html><HeAd><title>T</title></HeAd></html>");
        assert!(wrapped.starts_with("<html><HeAd><meta http-equiv=\"Content-Security-Policy\""));
    }
}
