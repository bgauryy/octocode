//! Translate ECMAScript `/u` JSON Schema patterns into equivalent Rust `regex`
//! patterns so every contract pattern runs on the linear-time automaton engine.
//!
//! Differences bridged here:
//! - `\w`/`\W`, `\d`/`\D`, `\b`/`\B` stay ASCII (ECMA-262 §22.2.2.9), whereas
//!   Rust `regex` defaults to Unicode word/digit classes.
//! - `\s`/`\S` match ECMA `WhiteSpace | LineTerminator` (includes U+FEFF BOM,
//!   excludes U+0085 NEL), whereas Rust `\s` uses Unicode `White_Space`.
//! - `.` matches any scalar value except ECMA `LineTerminator` (`\n`, `\r`,
//!   U+2028, U+2029).
//! - `\/` unescapes to `/`, `\0` to `\x00`, and `\uHHHH` to `\u{HHHH}`.
//! - Inside `[...]`, literal `[`, `&`, `~`, and non-range `-` are escaped so
//!   `regex-syntax` nested character classes and `--`/`&&`/`~~` set operators
//!   never reinterpret ECMA class literals.

use std::iter::Peekable;
use std::str::Chars;

/// ECMA-262 `WhiteSpace | LineTerminator` ranges inside `[...]`.
const ECMA_SPACE_RANGES: &str =
    r"\t-\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";

pub(super) fn to_rust_regex(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '.' => out.push_str(r"[^\n\r\u{2028}\u{2029}]"),
            '[' => translate_class(&mut chars, &mut out),
            '\\' => translate_outside_escape(&mut chars, &mut out),
            other => out.push(other),
        }
    }
    out
}

fn translate_outside_escape(chars: &mut Peekable<Chars<'_>>, out: &mut String) {
    let Some(esc) = chars.next() else {
        out.push('\\');
        return;
    };
    match esc {
        'w' => out.push_str("[A-Za-z0-9_]"),
        'W' => out.push_str("[^A-Za-z0-9_]"),
        'd' => out.push_str("[0-9]"),
        'D' => out.push_str("[^0-9]"),
        's' => {
            out.push('[');
            out.push_str(ECMA_SPACE_RANGES);
            out.push(']');
        }
        'S' => {
            out.push_str("[^");
            out.push_str(ECMA_SPACE_RANGES);
            out.push(']');
        }
        'b' => out.push_str(r"(?-u:\b)"),
        'B' => out.push_str(r"(?-u:\B)"),
        '/' => out.push('/'),
        '0' => out.push_str(r"\x00"),
        'u' => translate_unicode_escape(chars, out),
        other => {
            out.push('\\');
            out.push(other);
        }
    }
}

fn translate_unicode_escape(chars: &mut Peekable<Chars<'_>>, out: &mut String) {
    if chars.next_if_eq(&'{').is_some() {
        out.push_str(r"\u{");
        for ch in chars.by_ref() {
            out.push(ch);
            if ch == '}' {
                break;
            }
        }
        return;
    }
    let mut hex = [0 as char; 4];
    let mut count = 0usize;
    while count < 4 {
        if let Some(digit) = chars.next_if(char::is_ascii_hexdigit) {
            hex[count] = digit;
            count += 1;
        } else {
            break;
        }
    }
    if count == 4 {
        out.push_str(r"\u{");
        for digit in hex {
            out.push(digit);
        }
        out.push('}');
    } else {
        out.push_str(r"\u");
        for digit in &hex[..count] {
            out.push(*digit);
        }
    }
}

fn translate_class(chars: &mut Peekable<Chars<'_>>, out: &mut String) {
    let negated = chars.next_if_eq(&'^').is_some();
    if chars.next_if_eq(&']').is_some() {
        out.push_str(if negated {
            r"[\x00-\u{10ffff}]"
        } else {
            "[a&&b]"
        });
        return;
    }
    out.push('[');
    if negated {
        out.push('^');
    }
    let mut can_start_range = false;
    let mut in_range = false;
    while let Some(ch) = chars.next() {
        match ch {
            ']' => {
                out.push(']');
                return;
            }
            '-' => {
                if can_start_range && !in_range && chars.peek() != Some(&']') {
                    out.push('-');
                    in_range = true;
                    can_start_range = false;
                } else {
                    out.push_str(r"\-");
                    can_start_range = !in_range;
                    in_range = false;
                }
            }
            '[' | '&' | '~' => {
                out.push('\\');
                out.push(ch);
                can_start_range = !in_range;
                in_range = false;
            }
            '\\' => {
                let is_set = translate_class_escape(chars, out);
                if is_set {
                    can_start_range = false;
                    in_range = false;
                } else {
                    can_start_range = !in_range;
                    in_range = false;
                }
            }
            other => {
                out.push(other);
                can_start_range = !in_range;
                in_range = false;
            }
        }
    }
}

/// Returns `true` when the escape expands to a multi-character class set
/// (which cannot serve as a character-range endpoint).
fn translate_class_escape(chars: &mut Peekable<Chars<'_>>, out: &mut String) -> bool {
    let Some(esc) = chars.next() else {
        out.push('\\');
        return false;
    };
    match esc {
        'w' => {
            out.push_str("A-Za-z0-9_");
            true
        }
        'W' => {
            out.push_str("[^A-Za-z0-9_]");
            true
        }
        'd' => {
            out.push_str("0-9");
            true
        }
        'D' => {
            out.push_str("[^0-9]");
            true
        }
        's' => {
            out.push_str(ECMA_SPACE_RANGES);
            true
        }
        'S' => {
            out.push_str("[^");
            out.push_str(ECMA_SPACE_RANGES);
            out.push(']');
            true
        }
        'p' | 'P' => {
            out.push('\\');
            out.push(esc);
            if chars.next_if_eq(&'{').is_some() {
                out.push('{');
                for ch in chars.by_ref() {
                    out.push(ch);
                    if ch == '}' {
                        break;
                    }
                }
            }
            true
        }
        'b' => {
            out.push_str(r"\x08");
            false
        }
        '/' => {
            out.push('/');
            false
        }
        '0' => {
            out.push_str(r"\x00");
            false
        }
        'u' => {
            translate_unicode_escape(chars, out);
            false
        }
        other => {
            out.push('\\');
            out.push(other);
            false
        }
    }
}
