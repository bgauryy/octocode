use std::sync::Arc;

use crate::page_memo::PageMemo;
use crate::source_view::extraction::OMISSION_LINE;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::numbered::{GAP, push_numbered};
use octocode_syntax::minify::apply::{AS_IS_REASON, Lexing, WhitespaceOnly, compact_view, lex};

/// Where each source's comments and literals are, by its digest and path, so
/// later pages lay out lines without parsing again. Only byte offsets are
/// kept, never source text.
static LEXINGS: PageMemo<Arc<Lexing>> = PageMemo::reusable();

/// `viewFallback.reason` of a compact read served as content: compact kept
/// no fewer bytes than the content view of the same lines.
pub(super) const NOT_SMALLER: &str = "not-smaller";

/// `viewFallback.reason` of a view not made because its source's parse is
/// estimated to need more memory than the budget
/// ([`octocode_syntax::structural::parse_cost`]): no outline, and no compact
/// layout, which lexes with the same grammar.
pub(super) const TOO_LARGE: &str = "too-large";

/// Whether a parse of `source` is estimated past the memory budget: a
/// one-line minified file holds as many tokens as a far longer file.
pub(super) fn too_large(source: &str) -> bool {
    octocode_syntax::structural::parse_cost(source.as_bytes())
        > octocode_syntax::structural::parse_budget()
}

/// Why a rendered compact view holds what compaction removes elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unreduced {
    /// Only whitespace changes, for this reason.
    WhitespaceOnly(WhitespaceOnly),
    /// The format stays as it is: its comments and blank lines can be values.
    AsIs,
}

impl Unreduced {
    /// The `viewFallback.reason` that says so.
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::WhitespaceOnly(why) => why.reason(),
            Self::AsIs => AS_IS_REASON,
        }
    }
}

/// The bytes the content view serves for `selected`: each line under its
/// source number's gutter (`N\t`), an omission between windows as the gap
/// line, as the response numbers them.
pub(super) fn content_bytes(selected: &str, source_lines: Option<&[usize]>) -> usize {
    let gutter = |number: usize| {
        number
            .checked_ilog10()
            .map_or(1, |digits| digits as usize + 1)
            + 1
    };
    selected
        .split_inclusive('\n')
        .enumerate()
        .map(
            |(index, line)| match source_lines.map(|lines| lines.get(index)) {
                None => gutter(index + 1) + line.len(),
                Some(Some(&OMISSION_LINE)) => GAP.len(),
                Some(Some(&number)) => gutter(number) + line.len(),
                Some(None) => line.len(),
            },
        )
        .sum()
}

/// Compact the whole source, for its full lexical context (a selected range
/// may begin inside a literal whose delimiter is outside it), then project the
/// requested source lines. Every kept line carries the source line it is from.
/// Also returns why the view holds the source's comments, if it does. `None`
/// when the source is [`too_large`] to lex: nothing is parsed.
pub(super) fn render(
    full_source: &str,
    selected: &str,
    path: &str,
    source_lines: Option<&[usize]>,
    cancel: &impl CancellationCheck,
) -> Option<(String, Option<Unreduced>)> {
    rendered(full_source, selected, path, source_lines, cancel)
        .map(|view| (view.text, view.unreduced))
}

/// A compact view as served, and where each kept line's text sits in it.
pub(super) struct Rendered {
    pub(super) text: String,
    pub(super) unreduced: Option<Unreduced>,
    /// Each kept line's source number and the bytes of `text` after its
    /// gutter, its newline included, in order.
    pub(super) rows: Vec<(usize, std::ops::Range<usize>)>,
}

impl Rendered {
    /// The text of each selected source line as this view shows it, one
    /// line per selected line (an omission between windows skipped): a
    /// line the view removed is empty. Lines a match comparison sets beside
    /// the selection itself.
    pub(super) fn lines_of(&self, source_lines: &[usize]) -> String {
        let mut rows = self.rows.iter().peekable();
        let mut lines = String::with_capacity(self.text.len());
        for &number in source_lines
            .iter()
            .filter(|&&number| number != OMISSION_LINE)
        {
            while rows.peek().is_some_and(|(line, _)| *line < number) {
                rows.next();
            }
            if let Some((_, bytes)) = rows.next_if(|(line, _)| *line == number) {
                lines.push_str(
                    self.text
                        .get(bytes.clone())
                        .unwrap_or_default()
                        .trim_end_matches('\n'),
                );
            }
            lines.push('\n');
        }
        lines
    }
}

/// [`render`], keeping where each kept line sits.
pub(super) fn rendered(
    full_source: &str,
    selected: &str,
    path: &str,
    source_lines: Option<&[usize]>,
    cancel: &impl CancellationCheck,
) -> Option<Rendered> {
    let source = if source_lines.is_some() {
        full_source
    } else {
        selected
    };
    if too_large(source) {
        return None;
    }
    let view = compact_view(source, &lexing(source, path, cancel));
    let unreduced = if view.as_is {
        Some(Unreduced::AsIs)
    } else {
        view.whitespace_only.map(Unreduced::WhitespaceOnly)
    };
    let mut output = String::with_capacity(source.len());
    let mut rows = Vec::new();
    let mut push = |output: &mut String, line: usize, text: &str| {
        push_numbered(output, line, "");
        rows.push((line, output.len()..output.len() + text.len()));
        output.push_str(text);
    };
    let Some(wanted) = source_lines else {
        for row in &view.lines {
            push(&mut output, row.line, &row.text);
        }
        return Some(Rendered {
            text: output,
            unreduced,
            rows,
        });
    };
    let mut kept = view.lines.iter().peekable();
    for &number in wanted {
        if number == 0 {
            output.push_str(GAP);
            continue;
        }
        while kept.peek().is_some_and(|row| row.line < number) {
            kept.next();
        }
        if let Some(row) = kept.next_if(|row| row.line == number) {
            push(&mut output, row.line, &row.text);
        }
    }
    Some(Rendered {
        text: output,
        unreduced,
        rows,
    })
}

/// `source`'s lexing, from the store when an earlier page made it. A parse
/// ends when the request is cancelled or its deadline passes.
fn lexing(source: &str, path: &str, cancel: &impl CancellationCheck) -> Arc<Lexing> {
    let digest = octocode_engine::digest::sha256(source.as_bytes());
    if let Some(kept) = LEXINGS.get(&digest, path, Arc::clone) {
        return kept;
    }
    let stop = || {
        cancel.check().is_err()
            || cancel
                .deadline()
                .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    };
    let lexing = Arc::new(lex(source, path, &stop));
    if lexing.reusable() {
        LEXINGS.put(
            digest,
            path.to_owned(),
            lexing.heap_bytes(),
            Arc::clone(&lexing),
        );
    }
    lexing
}

#[cfg(test)]
mod tests;
