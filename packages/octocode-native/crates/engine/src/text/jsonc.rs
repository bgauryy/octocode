//! JSON with comments and trailing commas (`tsconfig.json` / `jsconfig.json` JSONC dialect).

use serde_json::Value;

/// Parse JSON with `//` line comments, `/* ... */` block comments, and trailing
/// commas in arrays or objects. Leading UTF-8 BOM is stripped if present.
#[must_use]
pub fn parse_jsonc(text: &str) -> Option<Value> {
    serde_json::from_str(&strip_jsonc(text)).ok()
}

/// Strip `//` line comments, `/* ... */` block comments, and trailing commas
/// outside string literals while preserving valid JSON structure.
#[must_use]
pub fn strip_jsonc(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    let mut chunk_start = 0;
    let mut in_string = false;
    // Byte offset in `out` of a comma that may turn out to precede `}` or `]`.
    let mut pending_comma: Option<usize> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if byte == b'\\' {
                let escaped_len = text
                    .get(index + 1..)
                    .and_then(|rest| rest.chars().next())
                    .map_or(0, char::len_utf8);
                index += 1 + escaped_len;
                continue;
            }
            if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => {
                pending_comma = None;
                in_string = true;
                index += 1;
            }
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                out.push_str(text.get(chunk_start..index).unwrap_or(""));
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                chunk_start = index;
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                out.push_str(text.get(chunk_start..index).unwrap_or(""));
                index += 2;
                while index < bytes.len()
                    && !(bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/'))
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
                out.push(' ');
                chunk_start = index;
            }
            b',' => {
                out.push_str(text.get(chunk_start..index).unwrap_or(""));
                pending_comma = Some(out.len());
                out.push(',');
                index += 1;
                chunk_start = index;
            }
            b'}' | b']' => {
                out.push_str(text.get(chunk_start..index).unwrap_or(""));
                if let Some(comma) = pending_comma.take() {
                    out.replace_range(comma..comma + 1, " ");
                }
                chunk_start = index;
                index += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' => index += 1,
            _ => {
                pending_comma = None;
                index += 1;
            }
        }
    }
    out.push_str(text.get(chunk_start.min(text.len())..).unwrap_or(""));
    out
}

#[cfg(test)]
mod tests;
