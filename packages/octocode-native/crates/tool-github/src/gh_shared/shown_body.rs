//! A body as GitHub shows it to a reader: the one text every view of a body
//! (a summary's preview, a `matchString` hit view, a character window, a
//! bot count) is cut from. Its HTML comments (`<!-- … -->`: a template's
//! prompts, a bot's metadata), which a rendered body hides, are left out,
//! and a collapsed `<details>` block that only repeats the body's visible
//! text folds to one marker ([`details`]). Text a reader sees stays as
//! GitHub stores it: a comment written as code (a code span, a fenced or
//! indented block) is shown, and so is any `<!--` the renderer might show
//! (escaped, unclosed, or in a form it reads as text).
use markdown::{Hidden, Scan, part};
use std::borrow::Cow;

mod details;
mod markdown;
#[cfg(test)]
mod tests;

/// `body` as a reader sees it ([module docs](self)).
pub(crate) fn body(body: &str) -> Cow<'_, str> {
    render(body).0
}

/// The notice both history tools give when a shown body left a comment out.
pub(crate) const OMITTED_NOTICE: &str =
    "Bodies omit HTML comments hidden by GitHub. Comments in code are preserved.";

/// Whether a comment was hidden is independent of folding duplicate details.
pub(crate) fn render(body: &str) -> (Cow<'_, str>, bool) {
    match without_html_comments(body) {
        Cow::Borrowed(body) => (details::fold_repeats(body), false),
        Cow::Owned(shown) => (Cow::Owned(details::fold_repeats(&shown).into_owned()), true),
    }
}

/// `text` less each HTML comment a renderer hides. A comment block that
/// fills its lines leaves with them, and the blocks around it stay apart (a
/// blank line stays between two lines of text, never two blank lines); an
/// inline comment leaves with the spaces before it when a space or the line
/// end follows it.
pub(super) fn without_html_comments(text: &str) -> Cow<'_, str> {
    if !text.contains("<!--") {
        return Cow::Borrowed(text);
    }
    let scan = Scan::of(text);
    if scan.hidden.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for hidden in &scan.hidden {
        match hidden {
            Hidden::Span(range) => {
                out.push_str(part(text, at..range.start.max(at)));
                at = at.max(range.end);
            }
            Hidden::Lines(range) => {
                out.push_str(part(text, at..range.start.max(at)));
                let end = range.end.max(at);
                let mut after = part(text, end..text.len()).split_inclusive('\n').peekable();
                at = end;
                if ends_blank(&out) {
                    // A blank line (or the start) before: the blank lines
                    // after add nothing.
                    while let Some(blank) =
                        after.next_if(|line| line.trim().is_empty() && line.ends_with('\n'))
                    {
                        at += blank.len();
                    }
                } else if after.peek().is_some_and(|line| !line.trim().is_empty()) {
                    // Text before and after: they stay two blocks.
                    out.push_str(if part(text, 0..end).ends_with("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    });
                }
            }
        }
    }
    out.push_str(part(text, at..text.len()));
    Cow::Owned(out)
}

/// Whether `out`, which ends at a line start, is empty or ends with a blank
/// line.
fn ends_blank(out: &str) -> bool {
    if out.is_empty() {
        return true;
    }
    out.strip_suffix('\n').is_some_and(|before| {
        before
            .rsplit_once('\n')
            .map_or(before, |(_, last)| last)
            .trim()
            .is_empty()
    })
}
