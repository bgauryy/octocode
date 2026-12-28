use grep_regex::RegexMatcherBuilder;

pub struct TextPatternValidationResult {
    pub valid: bool,
    pub error: Option<String>,
}

#[must_use]
pub fn validate_text_pattern(
    pattern: &str,
    fixed_string: bool,
    perl_regex: bool,
) -> TextPatternValidationResult {
    if pattern.is_empty() {
        return TextPatternValidationResult {
            valid: false,
            error: Some("pattern is empty — provide a non-empty search string".to_owned()),
        };
    }

    if fixed_string {
        return TextPatternValidationResult {
            valid: true,
            error: None,
        };
    }

    if perl_regex {
        return match crate::search::text_search::pcre2_builder().build(pattern) {
            Ok(_) => TextPatternValidationResult {
                valid: true,
                error: None,
            },
            Err(err) => TextPatternValidationResult {
                valid: false,
                error: Some(err.to_string()),
            },
        };
    }

    match RegexMatcherBuilder::new().build(pattern) {
        Ok(_) => TextPatternValidationResult {
            valid: true,
            error: None,
        },
        Err(err) => TextPatternValidationResult {
            valid: false,
            error: Some(err.to_string()),
        },
    }
}

/// Whether `pattern` matches a line break, which the line-by-line search
/// (multiline off, the default engine) rejects: it compiles as a regex but
/// not under the `\n` line terminator that search sets.
#[must_use]
pub fn matches_line_break(pattern: &str, fixed_string: bool) -> bool {
    let pattern = if fixed_string {
        regex::escape(pattern)
    } else {
        pattern.to_owned()
    };
    RegexMatcherBuilder::new().build(&pattern).is_ok()
        && RegexMatcherBuilder::new()
            .crlf(true)
            .line_terminator(Some(b'\n'))
            .build(&pattern)
            .is_err()
}

/// Whether a PCRE2 (`-P`) `pattern` explicitly matches a line break (`\n`,
/// `\r`, `\R`, `\x0a`, `\x{0a}`, `\v`, or literal newline outside a negated
/// character class) while compiling cleanly under PCRE2.
#[must_use]
pub fn pcre2_matches_line_break(pattern: &str) -> bool {
    if crate::search::text_search::pcre2_builder()
        .build(pattern)
        .is_err()
    {
        return false;
    }
    if matches_line_break(pattern, false) {
        return true;
    }
    let bytes = pattern.as_bytes();
    let mut i = 0usize;
    let mut in_class = false;
    let mut negated_class = false;
    let mut in_quote = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_quote {
            if b == b'\\' && bytes.get(i + 1) == Some(&b'E') {
                in_quote = false;
                i += 2;
                continue;
            }
            if b == b'\n' || b == b'\r' {
                return true;
            }
            i += 1;
            continue;
        }
        if b == b'\\' {
            let Some(&next) = bytes.get(i + 1) else {
                break;
            };
            if !in_class && next == b'Q' {
                in_quote = true;
                i += 2;
                continue;
            }
            if !negated_class {
                match next {
                    b'n' | b'r' | b'R' | b'v' => return true,
                    b'x' => {
                        if let Some(hex_val) = parse_pcre2_hex_escape(&bytes[i + 2..])
                            && matches!(hex_val, 0x0a | 0x0d)
                        {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            i += 2;
            continue;
        }
        if in_class {
            if b == b']' {
                in_class = false;
                negated_class = false;
                i += 1;
                continue;
            }
            if !negated_class && (b == b'\n' || b == b'\r') {
                return true;
            }
            i += 1;
            continue;
        }
        if b == b'[' {
            in_class = true;
            if bytes.get(i + 1) == Some(&b'^') {
                negated_class = true;
                i += 2;
            } else {
                negated_class = false;
                i += 1;
            }
            if bytes.get(i) == Some(&b']') {
                i += 1;
            }
            continue;
        }
        if b == b'\n' || b == b'\r' {
            return true;
        }
        i += 1;
    }
    false
}

fn parse_pcre2_hex_escape(rest: &[u8]) -> Option<u32> {
    if rest.first() == Some(&b'{') {
        let end = rest.iter().position(|&b| b == b'}')?;
        let digits = std::str::from_utf8(rest.get(1..end)?).ok()?;
        return u32::from_str_radix(digits, 16).ok();
    }
    let digits = std::str::from_utf8(rest.get(..2)?).ok()?;
    u32::from_str_radix(digits, 16).ok()
}

/// Whether `pattern`, read as a regex, means something its writer would
/// write a regex for: an alternation, a class of several characters, a
/// repetition, an anchor, or an escape. A pattern whose regex reading is one
/// fixed text by grouping alone (`pub(crate) fn` reads as `pubcrate fn`,
/// `arr[i]` as `arri`) is code written literally; `false` too for a pattern
/// that does not parse.
#[must_use]
pub fn regex_widens(pattern: &str) -> bool {
    use regex_syntax::hir::{Hir, HirKind};
    fn fixed(hir: &Hir) -> bool {
        match hir.kind() {
            HirKind::Empty | HirKind::Literal(_) => true,
            HirKind::Class(class) => class.literal().is_some(),
            HirKind::Capture(capture) => fixed(&capture.sub),
            HirKind::Concat(parts) => parts.iter().all(fixed),
            HirKind::Look(_) | HirKind::Repetition(_) | HirKind::Alternation(_) => false,
        }
    }
    regex_syntax::parse(pattern).is_ok_and(|hir| pattern.contains('\\') || !fixed(&hir))
}

/// `pattern` with each bracket or repetition operator that pairs with
/// nothing escaped, when only those keep it from parsing as a regex: code
/// written as text (`def route(`, `fn main() {`, `def map[|def imap`) reads
/// with them as themselves and the rest as the regex it is. `None` for a
/// pattern that parses, or that fails for another reason; `(?` opens group
/// syntax, never text.
#[must_use]
pub fn with_unpaired_as_text(pattern: &str) -> Option<String> {
    use regex_syntax::ast::{ErrorKind, parse::Parser};
    let mut read = pattern.to_owned();
    for _ in 0..=pattern.len() {
        let Err(error) = Parser::new().parse(&read) else {
            return (read != pattern).then_some(read);
        };
        let (head, tail) = read.split_at_checked(error.span().start.offset)?;
        let unpaired = match error.kind() {
            ErrorKind::GroupUnclosed => tail.starts_with('(') && !tail.starts_with("(?"),
            ErrorKind::GroupUnopened => tail.starts_with(')'),
            ErrorKind::ClassUnclosed => tail.starts_with('['),
            ErrorKind::RepetitionCountUnclosed | ErrorKind::RepetitionCountDecimalEmpty => {
                tail.starts_with('{')
            }
            ErrorKind::RepetitionMissing => tail.starts_with(['*', '+', '?', '{']),
            _ => false,
        };
        if !unpaired {
            return None;
        }
        read = format!("{head}\\{tail}");
    }
    None
}

#[cfg(test)]
mod tests;
