use super::types::{FileInput, LoadConfigResult};
use serde_json::Value;

fn strip_features(content: &str) -> String {
    let content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
    let chars: Vec<char> = content.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if !in_string && c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }
        if in_string {
            out.push(c);
            if let ('\\', Some(escaped)) = (c, next) {
                out.push(escaped);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            let mut j = i + 2;
            let mut closed = false;
            while j + 1 < chars.len() {
                if chars[j] == '*' && chars[j + 1] == '/' {
                    i = j + 2;
                    closed = true;
                    break;
                }
                j += 1;
            }
            if closed {
                continue;
            }
            // Leave unterminated `/*` intact so serde_json fails cleanly
            // instead of silently swallowing the rest of the document.
            for ch in &chars[i..] {
                out.push(*ch);
            }
            break;
        }
        out.push(c);
        i += 1;
    }
    let chars: Vec<char> = out.chars().collect();
    let mut clean = String::new();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            clean.push(c);
            if c == '\\' && i + 1 < chars.len() {
                clean.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_string = true;
            clean.push(c);
            i += 1;
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && (chars[j] == '}' || chars[j] == ']') {
                i += 1;
                continue;
            }
        }
        clean.push(c);
        i += 1;
    }
    clean
}
pub(crate) fn load_config(input: &FileInput) -> LoadConfigResult {
    let path = input.path().clone();
    match input {
        FileInput::Missing { .. } => LoadConfigResult {
            success: false,
            config: None,
            error: Some("Config file does not exist".into()),
            path,
        },
        FileInput::Unreadable { kind, .. } => LoadConfigResult {
            success: false,
            config: None,
            error: Some(format!("Failed to parse config file: {kind}")),
            path,
        },
        FileInput::Read { text, .. } => {
            let trimmed = text.strip_prefix('\u{FEFF}').unwrap_or(text);
            if trimmed.trim().is_empty() {
                return LoadConfigResult {
                    success: true,
                    config: Some(Value::Object(Default::default())),
                    error: None,
                    path,
                };
            }
            match serde_json::from_str::<Value>(&strip_features(trimmed)) {
                Ok(v) if v.is_object() => LoadConfigResult {
                    success: true,
                    config: Some(v),
                    error: None,
                    path,
                },
                Ok(_) => LoadConfigResult {
                    success: false,
                    config: None,
                    error: Some("Config file has invalid structure: must be a JSON object".into()),
                    path,
                },
                Err(e) => LoadConfigResult {
                    success: false,
                    config: None,
                    error: Some(format!("Failed to parse config file: {e}")),
                    path,
                },
            }
        }
    }
}
