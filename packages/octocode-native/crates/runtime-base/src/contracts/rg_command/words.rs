//! A command line read into words as a POSIX shell quotes them: single quotes
//! keep everything, double quotes keep all but `\"`, `\\`, `\$` and `` \` ``,
//! and a backslash outside quotes keeps the next character. No shell runs,
//! so what a shell would do beyond quoting (a pipe, a redirect, a second
//! command, a substitution or a variable) is refused, never approximated.
//! Characters a shell would glob (`*`, `?`, `[`) stay as written.

const ONE_COMMAND: &str = "one command, no shell";

/// What to write instead of the shell syntax a word met.
fn refusal(what: &str) -> String {
    format!(
        "rgCommand is {ONE_COMMAND}: drop the {what}. Counts: -c or --count-matches; file lists: -l; more rows: the reply's next.cursor; quote a pattern that holds | ; & < > $ or `."
    )
}

pub(super) fn split(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    // Whether a word is open: `''` is an empty word, not none.
    let mut open = false;
    let mut chars = command.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if open {
                    words.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            '\n' | '\r' | ';' => return Err(refusal("second command")),
            '|' => return Err(refusal("pipe")),
            '&' => return Err(refusal("second command (&)")),
            '<' | '>' => return Err(refusal("redirect")),
            '`' => return Err(refusal("command substitution")),
            '$' => {
                expansion(chars.peek().copied())?;
                word.push(c);
                open = true;
            }
            '#' if !open => return Err(refusal("comment (quote a pattern that starts with #)")),
            '\\' => {
                let escaped = chars.next().ok_or(
                    "rgCommand ends in a lone backslash: escape it as \\\\ or quote the pattern.",
                )?;
                word.push(escaped);
                open = true;
            }
            '\'' => {
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => word.push(inner),
                        None => return Err(unclosed('\'')),
                    }
                }
                open = true;
            }
            '"' => {
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => word.push(escaped),
                            Some(other) => {
                                word.push('\\');
                                word.push(other);
                            }
                            None => return Err(unclosed('"')),
                        },
                        Some('`') => return Err(refusal("command substitution")),
                        Some('$') => {
                            expansion(chars.peek().copied())?;
                            word.push('$');
                        }
                        Some(inner) => word.push(inner),
                        None => return Err(unclosed('"')),
                    }
                }
                open = true;
            }
            _ => {
                word.push(c);
                open = true;
            }
        }
    }
    if open {
        words.push(word);
    }
    Ok(words)
}

/// A `$` a shell would expand: `$(…)`, `${…}` or a variable name.
fn expansion(next: Option<char>) -> Result<(), String> {
    match next {
        Some('(') => Err(refusal("command substitution $(…)")),
        Some(c) if c == '{' || c == '_' || c.is_ascii_alphanumeric() => Err(refusal(
            "variable (no shell expands it; write its value, or quote a regex $ with single quotes)",
        )),
        _ => Ok(()),
    }
}

fn unclosed(quote: char) -> String {
    format!(
        "rgCommand has an unclosed {quote} quote: close it, or escape a literal {quote} with a backslash."
    )
}

/// `word` as one shell word: bare when it holds no character a shell reads,
/// else single-quoted.
pub(super) fn quoted(word: &str) -> String {
    let bare = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if bare {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}
