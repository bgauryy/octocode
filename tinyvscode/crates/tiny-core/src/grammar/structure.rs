//! Balanced delimiter ranges, using the language's lexer to exclude comments and strings.
use super::{Kind, Language, State};

/// Byte ranges including both delimiters, inner pairs first. Incomplete/mismatched pairs
/// are never invented. Callers can pass a bounded text window for interactive selection.
pub fn pairs(text: &str, language: &Language) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    let mut state = State::Code;
    let mut base = 0;
    for line in text.split_inclusive('\n') {
        let (spans, next) = language.line(line.trim_end_matches('\n'), state);
        state = next;
        for (range, kind) in spans {
            if matches!(kind, Kind::Text | Kind::Comment) {
                continue;
            }
            for (offset, ch) in line[range.clone()].char_indices() {
                let at = base + range.start + offset;
                if let Some(&(_, close)) = language.brackets.iter().find(|(open, _)| *open == ch) {
                    stack.push((at, close));
                } else if language.brackets.iter().any(|(_, close)| *close == ch)
                    && let Some((start, expected)) = stack.pop()
                {
                    if expected == ch {
                        out.push(start..at + ch.len_utf8());
                    } else {
                        stack.clear();
                    }
                }
            }
        }
        base += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_pairs_ignore_multiline_comments_and_strings() {
        let decl: tiny_plugin::LanguageDecl = serde_json::from_str(
            r#"{
            "extensions":["x"], "brackets":[["«","»"]],
            "quotes":["\""], "block_comment":["/*","*/"]
        }"#,
        )
        .unwrap();
        let language = Language::from(&decl);
        let text = "«\n/* »\n» */\n\"»\"\n«ok»\n»";
        let ranges = pairs(text, &language);
        assert_eq!(
            ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
            vec!["«ok»", text]
        );
        assert!(pairs("«broken", &language).is_empty());
    }
}
