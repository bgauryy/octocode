//! One row as one line, in the spirit of the history lines:
//! `"<id>[ <field>=<value>...][: <text>]"`. The identifier leads; each further
//! field of the row follows as one `<field>=<value>` token, in the row's key
//! order (a list joined by `,`); the text is what follows the first `": "`,
//! whatever it holds. A row holding a value no single token spells (one with
//! whitespace, a `,` in a list item, an object) stays the object: the line is
//! a lossless spelling of the row. securityCheck's advisories, artifactSearch's
//! search hits and clasify's parts are written here, as ghSearchRepo writes its
//! repositories.
use serde_json::{Map, Value};

/// Whether `text` is one token's value: not empty, no whitespace, and not
/// ending in `:` (which would read as the text's separator).
fn token(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_whitespace) && !text.ends_with(':')
}

/// Whether the string `text` is one token that reads back as a string: not a
/// spelling of another value (`123`, `1.5`, `true`, `null`).
fn text_token(text: &str) -> bool {
    token(text) && !serde_json::from_str::<Value>(text).is_ok_and(|value| !value.is_string())
}

/// `fields` as the line led by `id`: every field but those in `skip` and
/// `text` as a token, then `text`'s value (`""`: the row has none). `None`:
/// `id` is no token, or no token spells a field's name or value.
pub fn token_line(
    id: &str,
    fields: &Map<String, Value>,
    skip: &[&str],
    text: &str,
) -> Option<String> {
    if id.is_empty() || !token(id) {
        return None;
    }
    let mut line = id.to_owned();
    for (key, value) in fields {
        if key == text || skip.contains(&key.as_str()) {
            continue;
        }
        // The name is what stands before the token's first `=`.
        if !token(key) || key.contains('=') {
            return None;
        }
        let spelled = match value {
            Value::String(text) if text_token(text) => text.clone(),
            Value::String(_) => return None,
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            // A list reads back split at `,`: none is empty, no item is
            // empty or holds a `,`.
            Value::Array(items) if !items.is_empty() => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .filter(|item| !item.is_empty() && !item.contains(','))
                })
                .collect::<Option<Vec<_>>>()?
                .join(","),
            Value::Array(_) => return None,
            Value::Null | Value::Object(_) => return None,
        };
        if !token(&spelled) {
            return None;
        }
        line.push(' ');
        line.push_str(key);
        line.push('=');
        line.push_str(&spelled);
    }
    match fields.get(text) {
        None => {}
        Some(Value::String(text)) if !text.contains(['\n', '\r']) => {
            line.push_str(": ");
            line.push_str(text);
        }
        Some(_) => return None,
    }
    Some(line)
}

#[cfg(test)]
#[path = "token_line_tests.rs"]
mod tests;
