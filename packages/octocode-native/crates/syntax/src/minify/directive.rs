//! Comments a tool reads, which compact keeps: build constraints, compiler and
//! checker pragmas, triple-slash references. One shape covers them in every
//! grammar: a comment whose first word is machine syntax, not prose.

/// The comment openers of the linked grammars, longest first.
const OPENERS: &[&str] = &["///", "//!", "//", "/**", "/*!", "/*", "#", ";"];

/// Documentation comments have syntactic meaning even with prose as the
/// first word. Preserve safety justifications alongside the unsafe code.
pub(super) fn keep(comment: &str) -> bool {
    (comment.starts_with("///") && !comment.starts_with("////"))
        || comment.starts_with("//!")
        || (comment.starts_with("/**") && !comment.starts_with("/**/"))
        || comment.starts_with("/*!")
        || comment
            .strip_prefix("//")
            .is_some_and(|body| body.trim_start().starts_with("SAFETY:"))
        || is_directive(comment)
}

/// Whether `comment` is read by a tool. Its first word decides:
/// - Go's directive form, `go/ast` `isDirective` (`go_directive`);
/// - `@word` (`@ts-ignore`, `@flow`, `@__PURE__`), `#word` (a cgo
///   `#include`), `+word` (`+build`, `+kubebuilder:`), `<reference`;
/// - a lower-case `tool:` or `tool-word` (`type: ignore`, `noqa:`,
///   `eslint-disable-next-line`, `prettier-ignore`, `webpackChunkName:`);
/// - the `-*-` of an editor or encoding line (`-*- coding: utf-8 -*-`).
pub(super) fn is_directive(comment: &str) -> bool {
    let body = OPENERS
        .iter()
        .find_map(|opener| comment.strip_prefix(opener))
        .unwrap_or(comment);
    let first_line = body
        .lines()
        .map(|line| line.trim_start_matches(|c: char| c.is_whitespace() || c == '*'))
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let word = first_line.split_whitespace().next().unwrap_or("");
    let lower = word.starts_with(|c: char| c.is_ascii_lowercase());
    let sigil = |sigil: char| {
        word.strip_prefix(sigil)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    };
    let tool_word = lower
        && word
            .trim_end_matches(':')
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && (word.ends_with(':') || word.contains('-'));
    word.split(':')
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case("noqa"))
        || go_directive(body.trim_end())
        || sigil('@')
        || sigil('#')
        || sigil('+')
        || word.starts_with("<reference")
        || word == "-*-"
        || tool_word
}

/// Go's definition of a directive (`go/ast` `isDirective`), on a comment's
/// `body` after its opener: `line `, `extern ` or `export ` (`//line a.go:1`,
/// gccgo's `//extern`, cgo's `//export F`), or `[a-z0-9]+:[a-z0-9]`
/// (`//go:build`, `//nolint:errcheck`); also a body that is one lower-case
/// word (`//nolint`). Prose, commented-out code and argument labels written
/// against the opener (`/*cast const away*/`, `//if (n != 0)`, `/*unused*/`)
/// are none of these.
fn go_directive(body: &str) -> bool {
    let name = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    let tagged = body.split_once(':').is_some_and(|(before, after)| {
        !before.is_empty() && before.bytes().all(name) && after.bytes().next().is_some_and(name)
    });
    ["line ", "extern ", "export "]
        .iter()
        .any(|prefix| body.starts_with(prefix))
        || tagged
        || (body.starts_with(|c: char| c.is_ascii_lowercase()) && body.bytes().all(name))
}

#[cfg(test)]
mod tests;
