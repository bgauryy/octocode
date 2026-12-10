//! Minimal allocation-bounded JSON string/number/bool helpers for `wasm32-unknown-unknown`.

pub(crate) fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Extracts the string value of `"key":"..."` (with JSON escapes unescaped).
pub(crate) fn extract_str(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let mut from = 0;
    while let Some(rel) = json[from..].find(&needle) {
        let after_key = from + rel + needle.len();
        let rest = json[after_key..].trim_start();
        if let Some(after_colon) = rest.strip_prefix(':') {
            let val_start = after_colon.trim_start();
            if let Some(inner) = val_start.strip_prefix('"') {
                return parse_quoted(inner);
            }
            if val_start.starts_with("null") {
                return None;
            }
        }
        from = after_key;
    }
    None
}

fn parse_quoted(inner: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

pub(crate) fn extract_u64(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let rest = json[idx + needle.len()..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

pub(crate) fn extract_bool(json: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let idx = json.find(&needle)?;
    let rest = json[idx + needle.len()..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Counts quoted string items inside `"key":[ ... ]`.
pub(crate) fn extract_str_array(json: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let Some(idx) = json.find(&needle) else {
        return Vec::new();
    };
    let Some(rest) = json[idx + needle.len()..].trim_start().strip_prefix(':') else {
        return Vec::new();
    };
    let Some(mut cursor) = rest.trim_start().strip_prefix('[') else {
        return Vec::new();
    };
    let mut items = Vec::new();
    loop {
        cursor = cursor.trim_start();
        if cursor.is_empty() || cursor.starts_with(']') {
            break;
        }
        if let Some(after_quote) = cursor.strip_prefix('"') {
            if let Some((item, rem)) = take_quoted_with_rest(after_quote) {
                items.push(item);
                cursor = rem.trim_start();
                if let Some(after_comma) = cursor.strip_prefix(',') {
                    cursor = after_comma;
                }
                continue;
            }
        }
        break;
    }
    items
}

fn take_quoted_with_rest(inner: &str) -> Option<(String, &str)> {
    // Most strings have no escapes: copy them whole. Pushing one character at a time costs
    // hundreds of WebAssembly instructions each, which adds up over a long listing.
    let end = inner.find(['"', '\\'])?;
    if inner.as_bytes()[end] == b'"' {
        return Some((inner[..end].to_owned(), &inner[end + 1..]));
    }
    let mut out = String::new();
    let mut iter = inner.char_indices();
    while let Some((idx, ch)) = iter.next() {
        match ch {
            '"' => return Some((out, &inner[idx + 1..])),
            '\\' => {
                let (_, esc) = iter.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    None
}
