//! `block:true`: widen a line window to its enclosing declaration, so a read
//! that starts at (or inside) a function or class returns
//! through its end instead of stopping mid-body and forcing a re-read. Spans
//! come from the same declaration outline behind `view:"symbols"` and
//! clasify locate; a file type without one keeps the requested window.

mod recovery;

use super::types::{FetchCall, LineRange, NextCalls, local_fetch_query};
use crate::declarations::{self, Declared, all_declarations};
pub(super) use recovery::outline_recovery_warning;
use recovery::recovered_parse;

/// A file's outline as a block read widens with it: the multi-line
/// declarations, and the lines of the one-line ones (nothing to widen to,
/// which is not the same as no declaration at all).
struct Blocks {
    declared: Vec<Declared>,
    one_line: Vec<usize>,
}

impl Blocks {
    /// `None` when the file type has no outline or the outline is empty.
    /// A Markdown file's declarations are its sections ([`sections`]).
    fn of(content: &str, path: &str) -> Option<Self> {
        let mut outline = all_declarations(content, path).or_else(|| sections(content, path))?;
        if outline.is_empty() {
            return None;
        }
        // A field or short method owns a block inside its container. Keep
        // locals with their callable. Sweep in source order so each member
        // only checks its open ancestors, even in large generated files.
        outline.sort_by_key(|item| (item.start, std::cmp::Reverse(item.end)));
        let mut open = Vec::<usize>::new();
        let mut declared = Vec::<Declared>::new();
        let mut one_line = Vec::new();
        for item in outline {
            open.retain(|&at| declared[at].end > item.start);
            if item.end > item.start {
                open.push(declared.len());
            } else if !declarations::innermost(open.iter().map(|&at| &declared[at]), item.line)
                .is_some_and(|owner| {
                    owner.start < item.line
                        && !matches!(owner.kind.as_str(), "function" | "method" | "constructor")
                })
            {
                one_line.push(item.start);
                continue;
            }
            declared.push(item);
        }
        one_line.dedup();
        Some(Self { declared, one_line })
    }

    fn spans(&self) -> Vec<(usize, usize)> {
        self.declared.iter().map(|d| (d.start, d.end)).collect()
    }

    fn is_one_line(&self, line: usize) -> bool {
        self.one_line.binary_search(&line).is_ok()
    }
}

/// A Markdown file's sections ([`super::sections::sections`], the ranges a
/// search hit names its section by) as the declarations a block read
/// widens to.
pub(super) fn sections(content: &str, path: &str) -> Option<Vec<Declared>> {
    let sections = super::sections::sections(content, path)?
        .into_iter()
        .map(|section| Declared {
            name: section.name,
            kind: declarations::SECTION_KIND.to_owned(),
            line: section.line,
            start: section.line,
            end: section.end,
        })
        .collect();
    Some(sections)
}

/// `lines` as a warning names them: `line 4` or `lines 4, 9`.
fn named_lines(lines: &[usize]) -> String {
    let list = lines
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    match lines {
        [_] => format!("line {list}"),
        _ => format!("lines {list}"),
    }
}

/// Whether a source line is part of the doc comment or attribute run that
/// leads a declaration: a comment in the comment syntax of the file's
/// grammar, an attribute (`#[…]`) or a decorator (`@…`).
fn leads_declaration(path: &str, line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("#[")
        || line.starts_with('@')
        || octocode_syntax::signatures::is_comment_line(path, line).unwrap_or(false)
}

/// Declaration spans for a block read: each widened up over the doc
/// comments and attributes directly above it, so the window holds the
/// declaration as written. Document files skip this source-comment expansion.
fn block_spans(content: &str, path: &str, blocks: &Blocks) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = content.lines().collect();
    blocks
        .spans()
        .into_iter()
        .map(|span| with_docs(&lines, path, span))
        .collect()
}

/// `span` widened up over the doc comment and attribute run directly above
/// it. Document files keep the provided span.
fn with_docs(lines: &[&str], path: &str, (start, end): (usize, usize)) -> (usize, usize) {
    if matches!(
        octocode_runtime_base::content::classify_file_type(path),
        Some(octocode_runtime_base::content::FileType::Doc)
    ) {
        return (start, end);
    }
    let mut first = start;
    while first > 1
        && lines
            .get(first - 2)
            .is_some_and(|line| leads_declaration(path, line))
    {
        first -= 1;
    }
    (first, end)
}

/// The columns of a line's leading whitespace (a tab counts as one).
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Whether a line only closes a block: `end`, `}`, `)`, `]` (a closer may
/// carry a trailing `;`, `,` or `.method`).
fn closes_block(line: &str) -> bool {
    let text = line.trim();
    text.strip_prefix("end")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        || text.starts_with(['}', ')', ']'])
}

/// Whether `edge`, a line at or left of a block head's indent, does not end
/// the block but carries its body on: a lone opening brace on its own line
/// (Allman style: `{` under the head), or a closer that opens again
/// (`) {` after a wrapped parameter list, `} else {`). A `)` closer that
/// the next non-blank line answers with such a brace (`)` then `{`) carries
/// on too.
fn body_follows(lines: &[&str], edge: usize) -> bool {
    let text = lines[edge].trim();
    if text.starts_with('{') {
        return !text.contains('}');
    }
    if text.starts_with(['}', ')']) && text.ends_with('{') {
        return true;
    }
    text.starts_with(')')
        && lines[edge + 1..]
            .iter()
            .find(|line| !line.trim().is_empty())
            .is_some_and(|next| next.trim() == "{")
}

/// The 1-based last line of the block that starts at line `start`, judged by
/// indentation alone: the first later non-blank line indented no deeper than
/// the head ends it (a closing `end`/`}` is included, any other line is not).
/// A line at that indent that only opens the body (an Allman `{`, see
/// [`body_follows`]) does not end it: the scan goes on to the line that
/// closes the body. `None` when no later line ends it, so the block's edge is
/// unknown.
fn indented_end(lines: &[&str], start: usize) -> Option<usize> {
    let head = lines.get(start.checked_sub(1)?)?;
    let depth = indent_of(head);
    let mut from = start;
    loop {
        let offset = lines[from..]
            .iter()
            .position(|line| !line.trim().is_empty() && indent_of(line) <= depth)?;
        let edge = from + offset;
        if body_follows(lines, edge) {
            from = edge + 1;
            continue;
        }
        let end = if closes_block(lines[edge]) {
            edge + 1
        } else {
            // The block stops before the edge line and its blank lead-in.
            (start..=edge)
                .rev()
                .find(|line| !lines[line - 1].trim().is_empty())?
        };
        return Some(end.max(start));
    }
}

/// A block read of a file with no declaration outline (no grammar for its
/// language). Each window whose start line has a later line at its indent or
/// less is widened to that indentation-derived edge, and the warning says the
/// edge is an estimate, not parsed. Windows with no such line stay as
/// requested; for them the related read (the `read` slot, published in
/// `related[]`) reads the same file from their first line through its last
/// line, paged, so the declaration that starts there is read to its end
/// whatever spells it.
fn no_outline(
    content: &str,
    path: &str,
    starts: &[usize],
    mut windows: Vec<LineRange>,
    warnings: &mut Vec<String>,
    next: &mut NextCalls,
) -> Vec<LineRange> {
    let lines: Vec<&str> = content.lines().collect();
    let last = lines.len();
    let mut unbounded = vec![];
    let mut estimated = vec![];
    for (window, &start) in windows.iter_mut().zip(starts) {
        let open = window.end == local_fetch_query::OPEN_END;
        match indented_end(&lines, start) {
            // A range sent without `endLine` reads the block, not the file.
            Some(end) if open => {
                window.end = end;
                estimated.push((window.start, window.end));
            }
            Some(end) => {
                window.end = window.end.max(end);
                estimated.push((window.start, window.end));
            }
            // It already reads on to the file's end.
            None if open => {}
            None => unbounded.push(start),
        }
    }
    let read = unbounded
        .iter()
        .min()
        .filter(|first| **first <= last)
        .and_then(|first| local_fetch_query::ranges_lead(path, &[(*first as u64, last as u64)]));
    if !estimated.is_empty() {
        let spans: Vec<String> = estimated
            .iter()
            .map(|(first, end)| format!("{first}-{end}"))
            .collect();
        warnings.push(format!(
            "block: no declaration outline for {path}; the block edge is derived from indentation (an estimate, not parsed): lines {}.",
            spans.join(", ")
        ));
    }
    if !unbounded.is_empty() {
        warnings.push(format!(
            "block: no declaration outline for {path}; returned the requested lines{}.{}",
            if read.is_some() {
                "; the related read reads on to the file's end"
            } else {
                ""
            },
            recovered_parse(content, path, None).unwrap_or_default()
        ));
    }
    if let Some(read) = read {
        // A window with no edge is cut short of its declaration.
        next.read = Some(FetchCall::needed(read));
    }
    windows
}

/// Widen each range to the innermost declaration containing its first line,
/// whatever its length: the read's pages bound what one response holds. A
/// range sent without `endLine` ([`local_fetch_query::OPEN_END`]) ends with
/// its declaration; one no declaration encloses keeps reading to the file's
/// end, which the caller clips. Each widened declaration is named in
/// `named`.
pub(super) fn widen_ranges(
    content: &str,
    path: &str,
    ranges: Vec<LineRange>,
    warnings: &mut Vec<String>,
    named: &mut Vec<super::types::DeclaredBlock>,
    next: &mut NextCalls,
) -> Vec<LineRange> {
    let Some(blocks) = Blocks::of(content, path) else {
        let starts: Vec<usize> = ranges.iter().map(|range| range.start).collect();
        return no_outline(content, path, &starts, ranges, warnings, next);
    };
    let spans = block_spans(content, path, &blocks);
    let owners: Vec<(&Declared, (usize, usize))> =
        blocks.declared.iter().zip(spans.iter().copied()).collect();
    let (mut unenclosed, mut one_line) = (vec![], vec![]);
    let widened = ranges
        .into_iter()
        .map(|range| {
            let Some(&(owner, (first, last))) =
                declarations::innermost_by(&owners, range.start, |&(_, span)| span)
            else {
                if blocks.is_one_line(range.start) {
                    one_line.push(range.start);
                } else {
                    unenclosed.push(range.start);
                }
                return range;
            };
            name_block(named, owner, first);
            LineRange {
                start: first.min(range.start),
                // A range sent without `endLine` reads its declaration, not
                // the file's rest.
                end: if range.end == local_fetch_query::OPEN_END {
                    last
                } else {
                    last.max(range.end)
                },
            }
        })
        .collect();
    if !one_line.is_empty() {
        warnings.push(format!(
            "block: {} {} a one-line declaration, nothing to widen; returned the requested lines.",
            named_lines(&one_line),
            if one_line.len() == 1 {
                "holds"
            } else {
                "each hold"
            },
        ));
    }
    if !unenclosed.is_empty() {
        warnings.push(format!(
            "block: no declaration encloses {}; returned the requested lines.{}",
            named_lines(&unenclosed),
            recovered_parse(content, path, None).unwrap_or_default()
        ));
    }
    widened
}

/// Name `owner` in `blocks`, once: a declaration a block read widened to,
/// shown from line `first` (its doc comments and attributes, when above its
/// name line).
fn name_block(blocks: &mut Vec<super::types::DeclaredBlock>, owner: &Declared, first: usize) {
    if !owner.name.is_empty() && !blocks.iter().any(|block| block.line == owner.line) {
        blocks.push(super::types::DeclaredBlock {
            symbol_name: owner.name.clone(),
            kind: owner.kind.clone(),
            line: owner.line,
            end_line: owner.end,
            doc_start_line: (first < owner.line).then_some(first),
        });
    }
}

/// The warning of a block read whose `contextLines` sized nothing: every
/// match was widened to its declaration.
pub(super) const CONTEXT_UNUSED: &str =
    "contextLines unused: block:true read each match's whole declaration.";

/// Why the call-site `lines` of a block read kept their windows (another
/// match is a declaration head), named with the read that widens them.
fn call_site_warning(lines: &[usize]) -> String {
    match lines {
        [line] => format!(
            "block: line {line} kept its window: it is inside a declaration, not its head, and other matches are heads; a ranges read of it with block:true reads that declaration."
        ),
        _ => format!(
            "block: {} kept their windows: each is inside a declaration, not its head, and other matches are heads; a ranges read of each with block:true reads its declaration.",
            named_lines(lines)
        ),
    }
}

/// The shortest span enclosing each hit, in source order. Ties keep
/// declaration order, including for declarations whose docs overlap.
pub(super) fn hit_owners<'a, T>(
    items: &'a [T],
    hits: &'a [usize],
    span: impl Fn(&T) -> (usize, usize) + 'a,
) -> impl Iterator<Item = Option<&'a T>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    // A single hit needs no index. Otherwise sweep by start line, keeping
    // the shortest live declaration first. Each span enters at most once.
    let mut pending = Vec::new();
    if hits.len() > 1 {
        let first = hits[0];
        let last = hits[hits.len() - 1];
        pending.extend(items.iter().enumerate().filter_map(|(index, item)| {
            let (start, end) = span(item);
            (start <= last && end >= first).then_some((start, index, end))
        }));
        pending.sort_unstable();
    }
    let mut pending = pending.into_iter().peekable();
    let mut open = BinaryHeap::new();
    hits.iter().map(move |&hit| {
        if hits.len() == 1 {
            return declarations::innermost_by(items, hit, &span);
        }
        while let Some((start, index, end)) = pending.next_if(|&(start, _, _)| start <= hit) {
            if end >= hit {
                open.push(Reverse((end - start, index, end)));
            }
        }
        while open.peek().is_some_and(|&Reverse((_, _, end))| end < hit) {
            open.pop();
        }
        open.peek().map(|&Reverse((_, index, _))| &items[index])
    })
}

/// The hits on a declaration's doc comment that mention another declaration
/// whose name line is hit too: the reader asked for that one, and the comment
/// is no head of its own.
fn mentions(
    content: &str,
    hits: &[usize],
    by_hit: &[Option<&(&Declared, (usize, usize))>],
) -> std::collections::HashSet<usize> {
    let owned = || {
        hits.iter()
            .zip(by_hit)
            .filter_map(|(&hit, owner)| owner.map(|(declared, _)| (hit, *declared)))
    };
    let named: std::collections::HashSet<&str> = owned()
        .filter(|(hit, declared)| *hit == declared.line)
        .map(|(_, declared)| declared.name.as_str())
        .collect();
    if named.is_empty() || owned().all(|(hit, declared)| hit >= declared.line) {
        return std::collections::HashSet::new();
    }
    let lines: Vec<&str> = content.lines().collect();
    owned()
        .filter(|(hit, declared)| {
            *hit < declared.line
                && lines.get(hit - 1).is_some_and(|line| {
                    line.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
                        .any(|word| word != declared.name && named.contains(word))
                })
        })
        .map(|(hit, _)| hit)
        .collect()
}

/// Replace each match window with the innermost declaration containing the
/// matched line, whatever its length: the read's pages bound what one
/// response holds. When some hit is a declaration's own head, only those
/// hits widen: a call site of the declared name, or another declaration's
/// doc comment mentioning it ([`mentions`]), keeps its window instead of
/// reading that declaration whole. Each widened declaration is named in
/// `blocks`.
pub(super) fn widen_matches(
    content: &str,
    path: &str,
    hits: &[usize],
    windows: Vec<LineRange>,
    warnings: &mut Vec<String>,
    blocks: &mut Vec<super::types::DeclaredBlock>,
    next: &mut NextCalls,
) -> Vec<LineRange> {
    let Some(outline) = Blocks::of(content, path) else {
        return no_outline(content, path, hits, windows, warnings, next);
    };
    // Each declaration as written, its doc comments and attributes
    // included: a hit on its doc comment reads it, as a hit on its name does.
    let spans = block_spans(content, path, &outline);
    let owners: Vec<(&Declared, (usize, usize))> =
        outline.declared.iter().zip(spans.iter().copied()).collect();
    let by_hit: Vec<_> = hit_owners(&owners, hits, |&(_, span)| span).collect();
    let mentions = mentions(content, hits, &by_hit);
    // A declaration's own head: its doc comment through its name line.
    let declaration_first = hits
        .iter()
        .zip(&by_hit)
        .any(|(&hit, owner)| owner.is_some_and(|(declared, _)| hit <= declared.line));
    // A window wider than its hit line holds requested context.
    let context_asked = hits
        .iter()
        .zip(&windows)
        .any(|(&hit, window)| window.start != hit || window.end != hit);
    let mut unenclosed = vec![];
    let mut one_line = 0;
    let mut call_sites = vec![];
    // The declarations this read returns whole: a call site inside one is
    // already read.
    let mut returned: Vec<LineRange> = vec![];
    let widened: Vec<LineRange> = hits
        .iter()
        .zip(windows)
        .zip(by_hit)
        .map(|((&hit, window), owner)| match owner.copied() {
            Some((declared, span))
                if declaration_first && (hit > declared.line || mentions.contains(&hit)) =>
            {
                call_sites.push((hit, span));
                window
            }
            // A hit on the declaration's head and a hit inside it read the
            // same lines: the declaration as written, docs included, as a
            // `ranges` block read of any of its lines does.
            Some((declared, (start, end))) => {
                name_block(blocks, declared, start);
                returned.push(LineRange { start, end });
                LineRange { start, end }
            }
            None if outline.is_one_line(hit) => {
                one_line += 1;
                window
            }
            None => {
                unenclosed.push(hit);
                window
            }
        })
        .collect();
    // A call site inside a declaration this read returns whole kept a window
    // that declaration already holds: naming it would send the reader to
    // read it again.
    call_sites.retain(|&(hit, _)| {
        !returned
            .iter()
            .any(|block| block.start <= hit && hit <= block.end)
    });
    // Every hit reads its whole declaration, so no context window is left
    // for `contextLines` to size.
    if context_asked && call_sites.len() + one_line + unenclosed.len() == 0 {
        warnings.push(CONTEXT_UNUSED.to_owned());
    }
    // Several context windows can together show the entire caller. Only
    // point at a widening read when it would actually add source lines.
    if !call_sites.is_empty() {
        let shown = super::extraction::merge_ranges(widened.clone());
        let partial: Vec<usize> = call_sites
            .into_iter()
            .filter_map(|(hit, (start, end))| {
                (!super::extraction::covers(&shown, start, end)).then_some(hit)
            })
            .collect();
        if !partial.is_empty() {
            warnings.push(call_site_warning(&partial));
        }
    }
    // A one-line declaration's window already holds it whole, and `blocks`
    // against `matchedLines` shows which hits kept their windows. Only a
    // parse the parser recovered from, before an unenclosed hit, bounds what
    // the read may claim: the outline may miss the declaration enclosing it.
    if let Some(&last) = unenclosed.iter().max()
        && let Some(note) = recovered_parse(content, path, Some(last))
    {
        warnings.push(format!(
            "block: no declaration encloses {}; {} context window.{note}",
            named_lines(&unenclosed),
            if unenclosed.len() == 1 {
                "it kept its"
            } else {
                "each kept its"
            }
        ));
    }
    widened
}

#[cfg(test)]
mod tests;
