//! What a reader sees of a body. The corpus marks each HTML comment GitHub
//! hides with the word `hidden` and each `<!--` it shows (code, an escaped,
//! unclosed or malformed comment) with `kept`; GitHub's own renderer showed
//! the same text for every case with and without its `hidden` comments.
use super::details::fold_repeats;
use super::{body, without_html_comments};

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    text: String,
}

fn corpus() -> Vec<Case> {
    serde_json::from_str(include_str!("corpus.json")).expect("corpus")
}

/// `text` less each comment the corpus marks hidden, and each empty comment
/// (`<!-->`, `<!--->`, `<!---->`), which hides nothing.
fn marked_hidden_cut(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("<!--") {
        let after = &rest[open + 4..];
        let end = if after.starts_with('>') {
            Some(5)
        } else if after.starts_with("->") {
            Some(6)
        } else {
            after.find("-->").map(|close| 4 + close + 3)
        };
        let Some(end) = end else { break };
        let comment = &rest[open..open + end];
        out.push_str(&rest[..open]);
        if !comment.contains("hidden") && end > 7 {
            out.push_str(comment);
        }
        rest = &rest[open + end..];
    }
    out.push_str(rest);
    out
}

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

/// The words a reader sees are the body's, each hidden comment cut and
/// nothing else: every `<!--` shown as text stays, no hidden text is left.
#[test]
fn a_body_shows_every_word_a_reader_sees_and_no_comment_github_hides() {
    for case in corpus() {
        let shown = without_html_comments(&case.text);
        let expected = marked_hidden_cut(&case.text);
        assert_eq!(words(&shown), words(&expected), "{}: {shown:?}", case.name);
        assert!(!shown.contains("hidden"), "{}: {shown:?}", case.name);
        assert_eq!(
            shown.matches("kept").count(),
            case.text.matches("kept").count(),
            "{}: {shown:?}",
            case.name
        );
    }
}

/// Blank-line-separated blocks of `text` that hold anything.
fn blocks(text: &str) -> usize {
    text.replace("\r\n", "\n")
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .count()
}

/// Cutting a comment block keeps the blocks around it apart (two lines of
/// text stay two paragraphs), and leaves no blank line first and no run of
/// blank lines the body did not have.
#[test]
fn a_cut_comment_block_keeps_the_blocks_around_it() {
    for case in corpus() {
        let shown = without_html_comments(&case.text);
        let name = &case.name;
        assert_eq!(
            blocks(&shown),
            blocks(&marked_hidden_cut(&case.text)),
            "{name}: {shown:?}"
        );
        assert!(
            !shown.starts_with(['\r', '\n']) || case.text.starts_with(['\r', '\n']),
            "{name}: {shown:?}"
        );
        assert!(
            !shown.contains("\n\n\n") || case.text.contains("\n\n\n"),
            "{name}: {shown:?}"
        );
    }
}

/// A body with no comment GitHub hides is the body itself, not a copy.
#[test]
fn a_body_without_hidden_comments_is_borrowed() {
    for case in corpus() {
        if marked_hidden_cut(&case.text) == case.text {
            assert!(
                matches!(
                    without_html_comments(&case.text),
                    std::borrow::Cow::Borrowed(_)
                ),
                "{}",
                case.name
            );
        }
    }
}

fn prompt(summary: &str, prompt: &str) -> String {
    format!(
        "P2: The cache key ignores the locale, so two locales share one entry.\n\n<details>\n<summary>{summary}</summary>\n\n```text\n{prompt}\n```\n\n</details>\n\nAddressed in abc123."
    )
}

/// A collapsed block whose text is the body's visible text again folds to
/// one marker that names it; the visible text stays as it was.
#[test]
fn a_details_block_that_repeats_the_visible_text_folds_to_one_marker() {
    let text = prompt(
        "Prompt for AI agents",
        "The cache key ignores the locale,\n   so two locales share one entry.",
    );
    let folded = fold_repeats(&text);
    assert!(!folded.contains("```"), "{folded}");
    assert_eq!(folded.matches("folded").count(), 1, "{folded}");
    assert!(folded.contains("\"Prompt for AI agents\""), "{folded}");
    let (before, rest) = text.split_once("<details>").expect("block");
    let after = rest.split_once("</details>").expect("closed").1;
    assert!(
        folded.starts_with(before) && folded.ends_with(after),
        "{folded}"
    );
    assert!(folded.len() < text.len());
}

/// A block whose text adds anything to what the body shows (one word, a
/// file excerpt, an instruction) stays whole, as does an empty block.
#[test]
fn a_details_block_with_any_extra_text_stays_whole() {
    for extra in [
        "The cache key ignores the locale, so two locales share one entry. Fix it.",
        "At src/cache.rs, line 3: the cache key ignores the locale.\n@@ -1,2 +1,2 @@\n-key\n+key(locale)",
        "",
    ] {
        let text = prompt("Prompt for AI agents", extra);
        assert_eq!(fold_repeats(&text), text, "{extra:?}");
    }
    // A repeat of part of a word is not a repeat of the text.
    let text = prompt("Prompt", "he cache key ignores the locale");
    assert_eq!(fold_repeats(&text), text);
}

/// Two blocks that only repeat each other add the same text: neither is the
/// visible text, so both stay; a block written as code is text.
#[test]
fn blocks_that_repeat_each_other_or_sit_in_code_stay() {
    let block = "<details>\n<summary>Why</summary>\n\nonly here\n\n</details>";
    let twice = format!("Intro.\n\n{block}\n\n{block}\n");
    assert_eq!(fold_repeats(&twice), twice);
    let code =
        "Intro words.\n\n```html\n<details><summary>s</summary>Intro words.</details>\n```\n";
    assert_eq!(fold_repeats(code), code);
}

/// The review-bot finding of the corpus loses its metadata comment and
/// keeps its prompt block whole: the block adds the file excerpt and an
/// instruction to the finding it restates.
#[test]
fn a_review_bot_finding_keeps_a_prompt_that_adds_text() {
    let case = corpus()
        .into_iter()
        .find(|case| case.name.starts_with("review bot finding"))
        .expect("case");
    let shown = body(&case.text);
    assert!(!shown.contains("<!--"), "{shown}");
    assert!(
        shown.contains("<file context>") && shown.contains("Addressed in"),
        "{shown}"
    );
    assert!(!shown.contains("folded"), "{shown}");
}
