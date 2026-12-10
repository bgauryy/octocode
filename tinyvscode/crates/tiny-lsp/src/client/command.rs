//! Command lines as one string: split into words, and joined back.

use anyhow::{Result, bail};

/// Splits a command line into words: spaces separate them, except inside single quotes
/// (everything literal) or double quotes (where a backslash escapes `"` and `\`), and a
/// backslash outside quotes escapes a space, a quote or a backslash. Any other backslash is
/// kept, so an unquoted Windows path (`C:\tools\x.exe`) stays whole. An unclosed quote is an
/// error.
pub fn split_command(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    // Whether a word is open, so `''` makes an empty word.
    let mut open = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if open {
                    words.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            '\'' => {
                open = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => bail!("unclosed ' in the command `{line}`"),
                    }
                }
            }
            '"' => {
                open = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') if matches!(chars.peek(), Some('"' | '\\')) => {
                            word.extend(chars.next());
                        }
                        Some(c) => word.push(c),
                        None => bail!("unclosed \" in the command `{line}`"),
                    }
                }
            }
            '\\' => {
                open = true;
                match chars.peek() {
                    Some(&next) if next.is_whitespace() || matches!(next, '\'' | '"' | '\\') => {
                        word.push(next);
                        chars.next();
                    }
                    _ => word.push('\\'),
                }
            }
            c => {
                open = true;
                word.push(c);
            }
        }
    }
    if open {
        words.push(word);
    }
    Ok(words)
}

/// A word as [`split_command`] reads it back: unchanged when it holds nothing special,
/// otherwise in single quotes, or in double quotes when it holds a single quote.
pub fn quote_word(word: &str) -> String {
    let special = |c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '\\');
    if !word.is_empty() && !word.contains(special) {
        return word.to_owned();
    }
    if !word.contains('\'') {
        return format!("'{word}'");
    }
    let mut quoted = String::from('"');
    for c in word.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// Words joined into a command line that [`split_command`] splits back into the same words.
pub fn join_command<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| quote_word(word.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The variables a command line sets through a leading `env NAME=value …` (how a server that
/// needs `GEM_PATH` is written, see [`crate::detect::Found::command_line`]), and the words
/// that follow them. The launcher sets the variables itself, so the line also works where no
/// `env` program exists (Windows).
pub(crate) fn split_env_prefix(words: &[String]) -> (Vec<(String, String)>, &[String]) {
    let Some(rest) = words.strip_prefix(&["env".to_owned()]) else {
        return (Vec::new(), words);
    };
    let assignments = rest
        .iter()
        .take_while(|word| {
            word.split_once('=')
                .is_some_and(|(name, _)| is_env_name(name))
        })
        .count();
    let vars = rest[..assignments]
        .iter()
        .filter_map(|word| word.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    (vars, &rest[assignments..])
}

fn is_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod env_prefix_tests {
    use super::{join_command, split_command, split_env_prefix};

    #[test]
    fn a_leading_env_sets_variables_and_keeps_the_program() {
        let line = join_command(&[
            "env",
            "GEM_PATH=/h/gems dir",
            "A_1=x=y",
            "ruby-lsp",
            "--stdio",
        ]);
        let words = split_command(&line).unwrap();
        let (vars, rest) = split_env_prefix(&words);
        assert_eq!(
            vars,
            [
                ("GEM_PATH".to_owned(), "/h/gems dir".to_owned()),
                ("A_1".to_owned(), "x=y".to_owned())
            ]
        );
        assert_eq!(rest, ["ruby-lsp", "--stdio"]);
    }

    #[test]
    fn a_line_without_env_is_left_alone() {
        let words = split_command("gopls -rpc.trace").unwrap();
        let (vars, rest) = split_env_prefix(&words);
        assert!(vars.is_empty());
        assert_eq!(rest, words.as_slice());
        let words = split_command("env 1BAD=x prog").unwrap();
        assert_eq!(split_env_prefix(&words).1, ["1BAD=x", "prog"]);
    }
}
