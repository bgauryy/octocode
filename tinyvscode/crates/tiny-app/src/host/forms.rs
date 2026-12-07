//! CSP-locked HTML wrapper and `tinyplugin://submit` form parser for plugin settings pages.

use serde_json::{Map, Value};

/// Content-Security-Policy injected into every plugin local HTML form (`ui.open_form`).
/// Blocks all external scripts, stylesheets, fonts, frames, XHR/fetch, and navigations;
/// permits inline CSS, `data:` images, and `tinyplugin://` form submissions only.
pub const PLUGIN_FORM_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action tinyplugin:;";

/// Wraps a plugin's local `pages/*.html` markup with [`PLUGIN_FORM_CSP`].
pub fn wrap_plugin_form_html(raw_html: &str) -> String {
    let meta =
        format!(r#"<meta http-equiv="Content-Security-Policy" content="{PLUGIN_FORM_CSP}">"#);
    let lower = raw_html.to_ascii_lowercase();
    if let Some(head_idx) = lower.find("<head>") {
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
/// Multi-value keys become JSON arrays; single keys become JSON strings.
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
        let key = percent_decode(raw_k);
        let val = percent_decode(raw_v);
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

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        match bytes[idx] {
            b'+' => {
                out.push(b' ');
                idx += 1;
            }
            b'%' if idx + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[idx + 1]), hex_val(bytes[idx + 2])) {
                    out.push((hi << 4) | lo);
                    idx += 3;
                } else {
                    out.push(b'%');
                    idx += 1;
                }
            }
            other => {
                out.push(other);
                idx += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
