//! What a tool card may show of free-form arguments: commands verbatim with credentials masked,
//! and MCP / plugin arguments with secret-named fields masked, each bounded.
use serde_json::{Value, json};

pub(super) const MAX_SHOWN_BYTES: usize = 2 * 1024;
const MASK: &str = "[redacted]";
const TOKEN_PREFIXES: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "AKIA",
    "AIza",
    "-----BEGIN",
];

/// Whether a field, flag or variable name names a credential (`apiKey`, `GITHUB_TOKEN`,
/// `--password`, `Authorization`).
pub(super) fn secret_name(name: &str) -> bool {
    let lower = name.trim_start_matches('-').to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "authorization",
        "credential",
        "cookie",
        "session",
    ]
    .iter()
    .any(|word| lower.contains(word))
        || lower.ends_with("key")
        || lower.ends_with("auth")
}

fn bounded(text: &str) -> String {
    if text.len() <= MAX_SHOWN_BYTES {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(MAX_SHOWN_BYTES);
    format!("{}… ({} bytes)", &text[..end], text.len())
}

/// A shell command for display: `NAME=value` and `--flag=value` / `--flag value` with a secret
/// name, `Bearer`/`Basic` credentials and well-known token shapes become `[redacted]`.
pub(super) fn command(text: &str) -> String {
    let mut out = Vec::new();
    let mut mask_next = false;
    for word in text.split(' ') {
        let bare = word.trim_matches(['"', '\'']);
        let lower = bare.to_ascii_lowercase();
        if mask_next && matches!(lower.as_str(), "bearer" | "basic") {
            // `Authorization: Bearer <credential>`: the scheme stays, the credential goes.
            out.push(word.to_owned());
            continue;
        }
        if mask_next && !bare.is_empty() {
            let closing: String = word
                .chars()
                .rev()
                .take_while(|c| matches!(c, '"' | '\''))
                .collect();
            out.push(format!("{MASK}{closing}"));
            mask_next = false;
            continue;
        }
        if let Some((name, _)) = bare.split_once('=')
            && secret_name(name.trim_start_matches(['"', '\'']))
        {
            out.push(format!("{name}={MASK}"));
            continue;
        }
        if TOKEN_PREFIXES.iter().any(|p| bare.starts_with(p)) && bare.len() > 8 {
            out.push(MASK.to_owned());
            continue;
        }
        mask_next = matches!(lower.as_str(), "bearer" | "basic")
            || (bare.starts_with('-') && secret_name(bare) && !bare.contains('='))
            || (lower.ends_with(':') && secret_name(lower.trim_end_matches(':')));
        out.push(word.to_owned());
    }
    bounded(&out.join(" "))
}

/// Structured arguments for display: secret-named fields masked at any depth, strings shown as
/// commands are (credential shapes masked) and bounded.
pub(super) fn arguments(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, v)| {
                    let shown = if secret_name(name) {
                        json!(MASK)
                    } else {
                        arguments(v)
                    };
                    (name.clone(), shown)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(arguments).collect()),
        Value::String(text) => json!(command(text)),
        other => other.clone(),
    }
}
