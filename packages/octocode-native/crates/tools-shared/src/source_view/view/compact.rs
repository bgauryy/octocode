use std::sync::Arc;

use crate::page_memo::PageMemo;
use crate::source_view::extraction::OMISSION_LINE;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::numbered::{GAP, push_numbered};
use octocode_syntax::minify::apply::{AS_IS_REASON, Comments, Lexing, lex};

/// Where each source's comments and literals are, by its digest and path, so
/// later pages lay out lines without parsing again. Only byte offsets are
/// kept, never source text. A lexing says where comments are, not what
/// becomes of them, so auto and compact pages share one entry.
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

/// Cost of a view in serialized JSON string units. Auto prices both the
/// exact and compact walks without building another numbered source copy.
/// Explicit compact keeps its original raw-byte comparison.
pub(super) fn smaller(
    selected: &str,
    source_lines: Option<&[usize]>,
    compact: &str,
    auto: Option<(Option<usize>, usize)>,
) -> bool {
    use octocode_engine::json_size::string_body_units;
    use octocode_runtime_base::response::numbered::gutter_units;
    let measure = |text: &str| {
        if auto.is_some() {
            string_body_units(text)
        } else {
            text.len()
        }
    };
    let rows = selected
        .split_inclusive('\n')
        .enumerate()
        .map(|(index, line)| {
            let number = match source_lines.map(|lines| lines.get(index)) {
                None => index + 1,
                Some(Some(&OMISSION_LINE)) => return measure(GAP),
                Some(Some(&number)) => number,
                Some(None) => return measure(line),
            };
            // Interior empty rows and CRLF are already normalized in the exact
            // response. Don't claim them as savings even at page boundaries.
            if auto.is_some() && matches!(line, "\n" | "\r\n") {
                return 0;
            }
            let gutter = gutter_units(u64::try_from(number).unwrap_or(u64::MAX));
            let cr = if auto.is_some() && line.ends_with("\r\n") {
                string_body_units("\r")
            } else {
                0
            };
            gutter + measure(line) - cr
        });
    let Some((window, limit)) = auto else {
        return compact.len() < rows.sum::<usize>();
    };
    let room = super::super::pagination::line_page_bytes(window);
    let original = walk_cost(rows, room, limit, 0);
    let compact = walk_cost(
        compact.split_inclusive('\n').map(measure),
        room,
        limit,
        super::select::AUTO_MIN_SAVINGS,
    );
    compact.pages <= original.pages && compact.units < original.units
}

struct Cost {
    pages: usize,
    units: usize,
}

/// The page budget already reserves the surrounding row and continuation.
/// Require no extra estimated pages and count the extra flag on every page.
/// Charge long lines for each byte window, without allocating page slices.
fn walk_cost(rows: impl Iterator<Item = usize>, room: usize, limit: usize, marker: usize) -> Cost {
    let budget = room.saturating_sub(marker).max(1);
    let (mut pages, mut consumed, mut lines, mut total) = (0usize, 0usize, 0usize, 0usize);
    for size in rows {
        total += size;
        if lines == limit || consumed + size > budget {
            pages += usize::from(lines != 0);
            lines = 0;
            consumed = 0;
        }
        if size > budget {
            pages += size.div_ceil(budget);
        } else {
            lines += 1;
            consumed += size;
        }
    }
    pages += usize::from(lines != 0);
    Cost {
        pages,
        units: total + pages * marker,
    }
}

/// A compact view as served, and where each kept line's text sits in it.
pub(super) struct Rendered {
    pub(super) text: String,
    /// Each kept line's source number and the bytes of `text` after its
    /// gutter, its newline included, in order.
    rows: Vec<(usize, std::ops::Range<usize>)>,
}

impl Rendered {
    /// A removed line cannot stand in for a match, even an empty one.
    pub(super) fn contains_hits(&self, hits: &[usize]) -> bool {
        let mut rows = self.rows.iter().map(|(number, _)| number);
        hits.iter().all(|hit| rows.any(|number| number == hit))
    }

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

/// Lex the whole source (a range can start inside a literal), but copy only
/// selected rows. Only match reads need a second index into the output.
pub(super) fn rendered(
    full_source: &str,
    selected: &str,
    path: &str,
    source_lines: Option<&[usize]>,
    track_matches: bool,
    comments: Comments,
    cancel: &impl CancellationCheck,
) -> Result<Rendered, &'static str> {
    let source = if source_lines.is_some() {
        full_source
    } else {
        selected
    };
    if too_large(source) {
        return Err(TOO_LARGE);
    }
    let layout = lexing(source, path, cancel);
    if layout.as_is() {
        return Err(AS_IS_REASON);
    }
    if let Some(reason) = layout.fallback() {
        return Err(reason.reason());
    }
    let mut output = String::with_capacity(selected.len());
    let mut rows = Vec::new();
    let mut wanted = source_lines.map(|lines| lines.iter().copied().peekable());
    layout.visit_lines(source, comments, |line, text| {
        if let Some(wanted) = &mut wanted {
            // Advance past removed lines, preserving gaps between windows.
            while let Some(number) = wanted.next_if(|&number| number < line) {
                if number == OMISSION_LINE {
                    output.push_str(GAP);
                }
            }
            if wanted.next_if(|&number| number == line).is_none() {
                return;
            }
        }
        push_numbered(&mut output, line, "");
        if track_matches {
            rows.push((line, output.len()..output.len() + text.len()));
        }
        output.push_str(text);
    });
    // A final window may contain only removed lines.
    for number in wanted.into_iter().flatten() {
        if number == OMISSION_LINE {
            output.push_str(GAP);
        }
    }
    Ok(Rendered { text: output, rows })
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
