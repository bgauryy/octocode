//! The YAML view of the one compact JSON projection (`output.mcpResult:
//! yaml`): the same sealed tree, every key in the same order, in YAML block
//! style. A multi-line string is a literal block (`|`), its characters as
//! they are, with no escapes; a short list of scalars is one flow line.
//!
//! The view is built from the [`Sanitized`] envelope only, so it carries
//! exactly what redaction let through. Every scalar is written so that a YAML
//! 1.2 core-schema reader, and a YAML 1.1 reader, reads back the JSON value:
//! a string is plain only when no reader could take it for another type or
//! for syntax; otherwise it is quoted, and a character a quoted or block form
//! cannot hold as is is escaped in double quotes.

use crate::security::Sanitized;
use serde_json::{Map, Value};
use std::fmt::Write as _;

/// Spaces one nesting level adds.
const INDENT: usize = 2;
/// Widest flow list of scalars, its indentation included.
const FLOW_WIDTH: usize = 100;
/// Longest key, in bytes as written (quotes and escapes included), written as
/// an implicit key; YAML caps those at 1024 characters, and a UTF-8 byte
/// count is never below a UTF-16 or code-point count.
const IMPLICIT_KEY_BYTES: usize = 1000;

/// `content` as a YAML document.
#[must_use]
pub fn wire_yaml(content: &Sanitized) -> String {
    yaml(content)
}

/// `value` as a YAML document, ending in a newline.
#[must_use]
pub fn yaml(value: &Value) -> String {
    let mut out = String::new();
    match value {
        Value::Object(map) if !map.is_empty() => mapping(&mut out, map, 0),
        Value::Array(items) if !items.is_empty() => sequence(&mut out, items, 0),
        other => out.push_str(&inline(other, false)),
    }
    out.push('\n');
    out
}

/// A non-empty mapping, every key at column `indent`, without a final newline.
fn mapping(out: &mut String, map: &Map<String, Value>, indent: usize) {
    for (index, (key, value)) in map.iter().enumerate() {
        if index > 0 {
            out.push('\n');
            pad(out, indent);
        }
        let written = scalar(key, false);
        if written.len() > IMPLICIT_KEY_BYTES {
            out.push_str("? ");
            out.push_str(&quoted(key));
            out.push('\n');
            pad(out, indent);
            out.push(':');
        } else {
            out.push_str(&written);
            out.push(':');
        }
        after_indicator(out, value, indent, Owner::Key);
    }
}

/// A non-empty sequence, every `-` at column `indent`, without a final
/// newline.
fn sequence(out: &mut String, items: &[Value], indent: usize) {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
            pad(out, indent);
        }
        match item {
            // A compact mapping: its first key on the dash's line.
            Value::Object(map) if !map.is_empty() => {
                out.push_str("- ");
                mapping(out, map, indent + INDENT);
            }
            _ => {
                out.push('-');
                after_indicator(out, item, indent, Owner::Dash);
            }
        }
    }
}

/// What follows `key:` or `-` at column `indent`: one space and a scalar,
/// flow list or literal block, or a nested block on the next lines.
/// What a value at column `indent` follows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// `key:`: a list under it may start at the key's own column.
    Key,
    /// `-`: anything nested under it is indented past the dash.
    Dash,
}

fn after_indicator(out: &mut String, value: &Value, indent: usize, owner: Owner) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.push('\n');
            pad(out, indent + INDENT);
            mapping(out, map, indent + INDENT);
        }
        Value::Array(items) if !items.is_empty() => {
            if let Some(flow) = flow_list(items, indent) {
                out.push(' ');
                out.push_str(&flow);
            } else {
                // `key:` then `- item` lines at the key's column (a block
                // mapping's value may be a sequence at its own indentation);
                // under a dash, a nested list is indented past it.
                let column = if owner == Owner::Key {
                    indent
                } else {
                    indent + INDENT
                };
                out.push('\n');
                pad(out, column);
                sequence(out, items, column);
            }
        }
        Value::String(text) if text.contains('\n') => {
            out.push(' ');
            match literal(text, indent) {
                Some(block) => out.push_str(&block),
                None => out.push_str(&quoted(text)),
            }
        }
        other => {
            out.push(' ');
            out.push_str(&inline(other, false));
        }
    }
}

/// `[a, b]` when every item is a one-line scalar and the line fits.
fn flow_list(items: &[Value], indent: usize) -> Option<String> {
    let mut line = String::from("[");
    for (index, item) in items.iter().enumerate() {
        match item {
            Value::String(text) if text.contains('\n') => return None,
            Value::Array(_) | Value::Object(_) => return None,
            _ => {}
        }
        if index > 0 {
            line.push_str(", ");
        }
        line.push_str(&inline(item, true));
        if indent + line.len() > FLOW_WIDTH {
            return None;
        }
    }
    line.push(']');
    (indent + line.len() <= FLOW_WIDTH).then_some(line)
}

/// A value on one line: a scalar, `[]` or `{}`.
fn inline(value: &Value, flow: bool) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number_text(number),
        Value::String(text) => scalar(text, flow),
        Value::Array(_) => "[]".to_owned(),
        Value::Object(_) => "{}".to_owned(),
    }
}

/// A JSON number as every YAML reader reads it back: an integer as is; a
/// float with a `.` in its mantissa and a sign on its exponent (`1e-7` is a
/// string to a YAML 1.1 reader, `1.0e-7` a float to all).
fn number_text(number: &serde_json::Number) -> String {
    let text = number.to_string();
    if !number.is_f64() {
        return text;
    }
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (text.as_str(), None),
    };
    let mut written = mantissa.to_owned();
    if !written.contains('.') {
        written.push_str(".0");
    }
    if let Some(exponent) = exponent {
        written.push('e');
        if !exponent.starts_with(['+', '-']) {
            written.push('+');
        }
        written.push_str(exponent);
    }
    written
}

/// `text` as a one-line scalar: plain when it is read back as this string,
/// else single-quoted, else double-quoted with escapes.
fn scalar(text: &str, flow: bool) -> String {
    if plain(text, flow) {
        text.to_owned()
    } else if text.chars().all(|c| c != '\t' && verbatim(c)) {
        format!("'{}'", text.replace('\'', "''"))
    } else {
        quoted(text)
    }
}

/// Whether `text` reads back as this string unquoted. Strict: a string a
/// reader could take for a number, boolean, null, timestamp, an indicator
/// or a comment is quoted.
fn plain(text: &str, flow: bool) -> bool {
    let Some(first) = text.chars().next() else {
        return false;
    };
    if "-?:,[]{}#&*!|>'\"%@` \t".contains(first)
        || first.is_ascii_digit()
        || text.ends_with([' ', ':'])
        || text.contains(": ")
        || text.contains(" #")
        || !text.chars().all(|c| c != '\t' && verbatim(c))
        || (flow && text.contains([',', '[', ']', '{', '}', ':', '#', '?']))
        || reserved(text)
        || numberish(text)
    {
        return false;
    }
    // `+1`, `.5`, `+.inf`: number forms that do not start with a digit.
    !(matches!(first, '+' | '.')
        && text
            .chars()
            .nth(1)
            .is_some_and(|c| c.is_ascii_digit() || c == '.'))
}

/// Whether some reader's number pattern could take `text` for a number:
/// a sign, then only digits, `_` and `.`, then an optional exponent
/// (`.`, `._1`, `e5`, `E0425`, `+e5`). The YAML 1.1 float pattern makes
/// every part optional, so a lone `.` is a float to a reader that follows it.
fn numberish(text: &str) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit() || c == '_');
    mantissa
        .chars()
        .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
        && match exponent {
            None => !mantissa.is_empty(),
            Some(exponent) => {
                let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
                !exponent.is_empty() && digits(exponent)
            }
        }
}

/// The words a YAML 1.1 or 1.2 reader takes for null, a boolean, infinity,
/// not-a-number or a merge or value key.
fn reserved(text: &str) -> bool {
    matches!(
        text,
        "~" | "null"
            | "Null"
            | "NULL"
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
            | "y"
            | "Y"
            | "n"
            | "N"
            | ".inf"
            | ".Inf"
            | ".INF"
            | ".nan"
            | ".NaN"
            | ".NAN"
            | "<<"
            | "="
    )
}

/// Whether `c` may stand as itself in a plain, single-quoted or block
/// scalar: printable, and not a character some reader takes for a line
/// break or a byte-order mark.
fn verbatim(c: char) -> bool {
    matches!(c,
        '\t'
        | ' '..='~'
        | '\u{a0}'..='\u{2027}'
        | '\u{202a}'..='\u{d7ff}'
        | '\u{e000}'..='\u{fefe}'
        | '\u{ff00}'..='\u{fffd}'
        | '\u{10000}'..='\u{10ffff}')
}

/// `text` as a literal block after `key:` or `-` at column `indent`, or
/// `None` when a block cannot hold it as is.
fn literal(text: &str, indent: usize) -> Option<String> {
    if !text.chars().all(|c| c == '\n' || verbatim(c)) {
        return None;
    }
    let (body, chomp) = match text.strip_suffix('\n') {
        // Keep: the block ends with every trailing newline.
        Some(rest) if rest.ends_with('\n') => (rest, "+"),
        // Clip: one final newline.
        Some(rest) => (rest, ""),
        // Strip: no final newline.
        None => (text, "-"),
    };
    let lines: Vec<&str> = body.split('\n').collect();
    // A block of only blank or space-only lines: readers disagree on what
    // its spaces keep, so it is quoted.
    if lines
        .iter()
        .all(|line| line.chars().all(|c| c == ' ' || c == '\t'))
    {
        return None;
    }
    // The content's indentation, stated when the first line would mislead a
    // reader that infers it (leading spaces or a tab, or an empty first line).
    let indicator = if text.starts_with([' ', '\t', '\n']) {
        INDENT.to_string()
    } else {
        String::new()
    };
    let mut block = format!("|{indicator}{chomp}");
    for line in lines {
        block.push('\n');
        if !line.is_empty() {
            pad(&mut block, indent + INDENT);
            block.push_str(line);
        }
    }
    Some(block)
}

/// `text` double-quoted: `"` and `\` escaped, and every character a YAML
/// reader would not keep as is written as an escape.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if verbatim(c) => out.push(c),
            c if u32::from(c) <= 0xffff => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => {
                let _ = write!(out, "\\U{:08x}", u32::from(c));
            }
        }
    }
    out.push('"');
    out
}

fn pad(out: &mut String, columns: usize) {
    out.extend(std::iter::repeat_n(' ', columns));
}

#[cfg(test)]
#[path = "yaml_tests.rs"]
mod tests;
