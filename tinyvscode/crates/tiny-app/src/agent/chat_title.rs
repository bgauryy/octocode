//! A chat's name from its first prompt, as a person would name it: the gist of the first
//! line of prose, without greetings, requests to the agent, markup, code or full paths.
//! The one naming rule for Tiny Agent tabs, CLI tabs and the session lists.

/// Words a prompt opens with that ask rather than say what the chat is about.
const OPENERS: &[&str] = &[
    "hi", "hello", "hey", "ok", "okay", "so", "please", "pls", "plz", "can you", "could you",
    "would you", "will you", "i want you to", "i need you to", "i'd like you to",
    "i would like you to", "help me", "help me to", "let's", "lets", "now",
];

/// The title of a chat whose first prompt is `prompt`, at most `chars` long; `None` when
/// the prompt holds no words to name it by.
pub(crate) fn chat_title(prompt: &str, chars: usize) -> Option<String> {
    let line = first_prose_line(prompt)?;
    let words: Vec<String> = line.split_whitespace().filter_map(word).collect();
    let mut text = strip_openers(&words.join(" "));
    text = text
        .trim_end_matches(|c: char| matches!(c, '?' | '!' | '.' | ':' | ',' | ';'))
        .to_owned();
    let mut letters = text.chars();
    let first = letters.next()?;
    let text: String = first.to_uppercase().chain(letters).collect();
    Some(shorten(&text, chars))
}

/// The first line outside code blocks that holds a word, without list, quote or heading marks.
fn first_prose_line(prompt: &str) -> Option<&str> {
    let mut in_code = false;
    for line in prompt.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
        if !in_code && line.chars().any(char::is_alphanumeric) {
            return Some(line);
        }
    }
    None
}

/// One word as a title shows it: a path or file mention by its file name, a link by its
/// host, markup dropped; `None` for a word left empty.
fn word(raw: &str) -> Option<String> {
    let bare = raw.trim_matches(|c: char| matches!(c, '`' | '*' | '_' | '"' | '\'' | '(' | ')'));
    let bare = bare.strip_prefix('@').unwrap_or(bare);
    let shown = if let Some(rest) = bare.split_once("://").map(|(_, rest)| rest) {
        rest.split('/').next().unwrap_or(rest)
    } else if bare.contains('/') && !bare.ends_with('/') {
        bare.rsplit('/').next().unwrap_or(bare)
    } else {
        bare
    };
    (!shown.is_empty()).then(|| shown.to_owned())
}

/// `text` without the greetings and requests it opens with, compared without case.
fn strip_openers(text: &str) -> String {
    let mut rest = text.trim();
    loop {
        let lower = rest.to_lowercase();
        let found = OPENERS.iter().filter(|opener| {
            lower.strip_prefix(**opener).is_some_and(|after| {
                after.is_empty() || after.starts_with(|c: char| c == ' ' || c == ',' || c == '!')
            })
        });
        let Some(longest) = found.max_by_key(|opener| opener.len()) else {
            break;
        };
        let after = rest[longest.len()..].trim_start_matches([' ', ',', '!']);
        if after.is_empty() {
            break;
        }
        rest = after;
    }
    rest.to_owned()
}

/// `text` cut to at most `chars`, at a word end when one is near, with `…` when cut.
fn shorten(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_owned();
    }
    let room = chars.saturating_sub(1);
    let cut: String = text.chars().take(room).collect();
    let at_word = cut
        .rfind(' ')
        .filter(|at| cut[..*at].chars().count() * 3 >= room * 2)
        .map_or(cut.as_str(), |at| &cut[..at]);
    format!("{}…", at_word.trim_end_matches([' ', ',', ';', ':']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_drops_greetings_requests_and_markup() {
        let cases = [
            ("hi, can you please fix the login bug?", "Fix the login bug"),
            ("Please explain `parse_args`", "Explain parse_args"),
            ("## Refactor the cache layer\nmore", "Refactor the cache layer"),
            ("i want you to add dark mode!", "Add dark mode"),
            ("help me", "Help me"),
        ];
        for (prompt, title) in cases {
            assert_eq!(chat_title(prompt, 60).as_deref(), Some(title), "{prompt}");
        }
    }

    #[test]
    fn paths_and_links_shorten_to_what_names_them() {
        assert_eq!(
            chat_title("why does @src/agent/chat_tabs.rs panic", 60).as_deref(),
            Some("Why does chat_tabs.rs panic")
        );
        assert_eq!(
            chat_title("summarize https://example.org/a/b/c", 60).as_deref(),
            Some("Summarize example.org")
        );
    }

    #[test]
    fn code_blocks_are_not_a_title() {
        let prompt = "```\nfn main() {}\n```\nwhat does this do?";
        assert_eq!(chat_title(prompt, 60).as_deref(), Some("What does this do"));
        assert_eq!(chat_title("```\nonly code\n```", 60), None);
        assert_eq!(chat_title("  \n?!", 60), None);
    }

    #[test]
    fn a_long_title_ends_at_a_word_within_its_bound() {
        let prompt = "migrate every settings page to the new design tokens and layout grid";
        for chars in [12, 20, 28, 40] {
            let title = chat_title(prompt, chars).unwrap();
            assert!(title.chars().count() <= chars, "{title}");
            assert!(title.ends_with('…'));
            assert!(!title.contains(" …"), "{title}");
        }
    }
}
