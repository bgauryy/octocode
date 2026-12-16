//! Source geometry shared by section assessment and declaration-aware readers.
use std::ops::Range;
use std::path::Path;

use octocode_engine::text::LineIndex;

#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub target: Range<usize>,
    pub context: Vec<Range<usize>>,
    pub kind: String,
    pub name: Option<String>,
}

/// The path a rendered page's text is outlined by: a page is rendered as
/// Markdown, its headings as `#` marks
/// ([`crate::source_capture::url`]), so it is cut at its headings as a
/// Markdown file is.
pub(crate) const PAGE_OUTLINE: &str = "page.md";

#[derive(Clone, Debug)]
pub(crate) struct Declaration {
    pub bytes: Range<usize>,
    pub heading: Range<usize>,
    pub kind: String,
    pub name: String,
    /// Its name heads every byte of it, as a document section's heading
    /// does: a part cut from it is still named by it. A code declaration's
    /// name stands only for the whole declaration.
    pub heads: bool,
}

/// Parser columns use UTF-16. Convert through the same index as graph/LSP.
pub(crate) fn declarations(source: &str, path: &Path) -> Vec<Declaration> {
    let Some(document) =
        octocode_tools_shared::declarations::file_document(source, &path.to_string_lossy())
    else {
        return Vec::new();
    };
    let index = LineIndex::tree_sitter(source);
    let mut declarations = document
        .declarations
        .iter()
        .filter_map(|declaration| {
            let position = |point: &octocode_engine::graph::GraphPosition| {
                index.position_to_byte(source, point.line, point.character) as usize
            };
            let start = position(&declaration.range.start);
            let start = declaration
                .doc_line
                .map_or(start, |line| {
                    index.position_to_byte(source, line, 0) as usize
                })
                .min(start);
            let end = position(&declaration.range.end);
            if start >= end
                || end > source.len()
                || !source.is_char_boundary(start)
                || !source.is_char_boundary(end)
            {
                return None;
            }
            let heading_end = position(&declaration.selection_range.end).clamp(start, end);
            Some(Declaration {
                bytes: start..end,
                heading: start..heading_end,
                kind: declaration.kind.clone(),
                name: declaration.name.clone(),
                heads: false,
            })
        })
        .collect::<Vec<_>>();
    declarations.sort_by_key(|declaration| (declaration.bytes.start, declaration.bytes.end));
    declarations
}

/// What a plan cuts `source` at: a Markdown document's sections (a page
/// rendered as Markdown included, [`PAGE_OUTLINE`]), each its heading
/// through the line before the next heading of the same or a higher level,
/// so a section holds its subsections; else the parser's declarations.
fn outline(source: &str, path: &Path) -> Vec<Declaration> {
    let named = path.to_string_lossy();
    let Some(sections) = octocode_tools_shared::source_view::sections::sections(source, &named)
    else {
        return declarations(source, path);
    };
    let starts = octocode_engine::text::line_starts(source);
    // Byte where 1-based `line` starts; past the last line, the end.
    let at = |line: usize| {
        line.checked_sub(1)
            .and_then(|index| starts.get(index))
            .copied()
            .unwrap_or(source.len())
    };
    sections
        .into_iter()
        .filter_map(|section| {
            let bytes = at(section.line)..at(section.end + 1);
            (bytes.start < bytes.end).then(|| Declaration {
                heading: bytes.start..at(section.line + 1).min(bytes.end),
                bytes,
                kind: octocode_tools_shared::declarations::SECTION_KIND.to_owned(),
                name: section.name,
                heads: true,
            })
        })
        .collect()
}

/// Every selected byte belongs to exactly one target. A declaration is kept
/// whole when it fits; oversized containers expose nested declarations and
/// their intervening source. Text fallback cuts only at UTF-8 boundaries,
/// at a paragraph edge when one fits; text inside a document section is
/// named by the innermost section that holds it.
pub(crate) fn visit<E>(
    source: &str,
    path: &Path,
    selected: &[Range<usize>],
    target_chars: usize,
    mut emit: impl FnMut(Section) -> Result<bool, E>,
) -> Result<bool, E> {
    let declarations = outline(source, path);
    let target_chars = target_chars.max(1);
    let mut cursor = 0;
    let mut active = Vec::new();
    for selection in selected {
        let mut offset = selection.start;
        while offset < selection.end {
            while let Some(declaration) = declarations
                .get(cursor)
                .filter(|declaration| declaration.bytes.start <= offset)
            {
                active.push(declaration);
                cursor += 1;
            }
            active.retain(|declaration| declaration.bytes.end > offset);
            let declaration_start = declarations
                .get(cursor)
                .filter(|declaration| {
                    declaration.bytes.start <= selection.end
                        && trivia_end(source, offset, declaration.bytes.start, target_chars)
                            == declaration.bytes.start
                })
                .map_or(offset, |declaration| declaration.bytes.start);
            let declaration = active
                .iter()
                .copied()
                .chain(
                    declarations[cursor..]
                        .iter()
                        .take_while(|declaration| declaration.bytes.start == declaration_start),
                )
                .filter(|declaration| {
                    declaration.bytes.start == declaration_start
                        && declaration.bytes.end <= selection.end
                        && source
                            .get(offset..declaration.bytes.end)
                            .unwrap_or("")
                            .chars()
                            .take(target_chars.saturating_add(1))
                            .count()
                            <= target_chars
                })
                .max_by_key(|declaration| declaration.bytes.end);
            let (end, kind, name) = if let Some(declaration) = declaration {
                let next = declarations[cursor..]
                    .iter()
                    .find(|next| next.bytes.start >= declaration.bytes.end)
                    .map_or(selection.end, |next| next.bytes.start.min(selection.end));
                let used = source
                    .get(offset..declaration.bytes.end)
                    .unwrap_or("")
                    .chars()
                    .count();
                // Closing delimiters before the next declaration end a
                // container this one is the last of: they travel with it.
                let rest = source.get(declaration.bytes.end..next).unwrap_or("");
                let closes = rest.contains(['}', ')', ']'])
                    && rest
                        .chars()
                        .all(|c| c.is_whitespace() || matches!(c, '}' | ')' | ']' | ';' | ','))
                    && rest.chars().count() <= target_chars - used;
                (
                    if closes {
                        next
                    } else {
                        whitespace_end(source, declaration.bytes.end, next, target_chars - used)
                    },
                    declaration.kind.clone(),
                    Some(declaration.name.clone()),
                )
            } else {
                let mut next = declarations
                    .get(cursor)
                    .map_or(selection.end, |declaration| {
                        declaration.bytes.start.min(selection.end)
                    });
                // Attributes before a declaration too large to keep whole
                // open its heading instead of standing alone.
                if next < selection.end
                    && trivia_end(source, offset, next, target_chars) == next
                    && !declarations[cursor..]
                        .iter()
                        .take_while(|declaration| declaration.bytes.start == next)
                        .any(|declaration| {
                            declaration.bytes.end <= selection.end
                                && source
                                    .get(next..declaration.bytes.end)
                                    .unwrap_or("")
                                    .chars()
                                    .count()
                                    <= target_chars
                        })
                {
                    next = declarations[cursor..]
                        .iter()
                        .find(|declaration| declaration.bytes.start > next)
                        .map_or(selection.end, |declaration| {
                            declaration.bytes.start.min(selection.end)
                        });
                }
                let end = text_end(source, offset, next, target_chars);
                let kind = if end < next { "fragment" } else { "text" };
                // The innermost section holding the text heads it.
                let heading = active
                    .iter()
                    .filter(|declaration| declaration.heads)
                    .max_by_key(|declaration| {
                        (
                            declaration.bytes.start,
                            std::cmp::Reverse(declaration.bytes.end),
                        )
                    })
                    .map(|declaration| declaration.name.clone());
                (end, kind.to_owned(), heading)
            };
            let target = offset..end;
            let context = context_ranges(source, selection, &target, &active, target_chars / 4);
            if !emit(Section {
                target,
                context,
                kind,
                name,
            })? {
                return Ok(false);
            }
            offset = end;
        }
    }
    Ok(true)
}

fn whitespace_end(source: &str, start: usize, end: usize, chars: usize) -> usize {
    source
        .get(start..end)
        .unwrap_or("")
        .char_indices()
        .take(chars)
        .take_while(|(_, character)| character.is_whitespace())
        .fold(start, |_, (byte, character)| {
            start + byte + character.len_utf8()
        })
}

/// The end of leading trivia from `start`: whitespace and whole lines that
/// are only an attribute or decorator (`#[..]`, `#![..]`, `@name`), which
/// belong to the declaration after them.
fn trivia_end(source: &str, start: usize, end: usize, chars: usize) -> usize {
    let mut offset = whitespace_end(source, start, end, chars);
    while offset < end {
        let line_end = source
            .get(offset..end)
            .unwrap_or("")
            .find('\n')
            .map_or(end, |index| offset + index + 1);
        let line = source.get(offset..line_end).unwrap_or("").trim();
        let attribute = ((line.starts_with("#[") || line.starts_with("#!["))
            && line.ends_with(']'))
            || line.starts_with('@');
        if !attribute {
            break;
        }
        offset = whitespace_end(source, line_end, end, chars);
    }
    offset
}

fn text_end(source: &str, start: usize, end: usize, chars: usize) -> usize {
    let text = source.get(start..end).unwrap_or("");
    let maximum = text
        .char_indices()
        .nth(chars)
        .map_or(end, |(byte, _)| start + byte);
    if maximum == end {
        return end;
    }
    // Prefer complete paragraphs, then complete lines, then whitespace.
    let prefix = source.get(start..maximum).unwrap_or("");
    prefix
        .rfind("\n\n")
        .map(|byte| start + byte + 2)
        .or_else(|| prefix.rfind('\n').map(|byte| start + byte + 1))
        .or_else(|| {
            prefix
                .char_indices()
                .rev()
                .find(|(_, c)| c.is_whitespace())
                .map(|(byte, c)| start + byte + c.len_utf8())
        })
        .filter(|&boundary| boundary > start)
        .unwrap_or(maximum)
}

fn context_ranges(
    source: &str,
    selection: &Range<usize>,
    target: &Range<usize>,
    declarations: &[&Declaration],
    mut chars: usize,
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    // Outer headings keep lexical ownership without copying a whole parent.
    for declaration in declarations
        .iter()
        .filter(|declaration| {
            declaration.bytes.start >= selection.start
                && declaration.bytes.start < target.start
                && declaration.bytes.end >= target.end
        })
        .rev()
    {
        let heading = declaration.heading.start..declaration.heading.end.min(target.start);
        let cost = source.get(heading.clone()).unwrap_or("").chars().count();
        if cost > 0
            && cost <= chars
            && !ranges.iter().any(|other: &Range<usize>| {
                other.start <= heading.start && other.end >= heading.end
            })
        {
            chars -= cost;
            ranges.push(heading);
        }
    }
    if chars > 0 && target.start > 0 {
        let start = source
            .get(selection.start..target.start)
            .unwrap_or("")
            .char_indices()
            .rev()
            .nth(chars.saturating_sub(1))
            .map_or(selection.start, |(byte, _)| selection.start + byte);
        if start < target.start {
            ranges.push(start..target.start);
        }
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(previous) = merged.last_mut()
            && previous.end >= range.start
        {
            previous.end = previous.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

pub(crate) mod grouped;
pub(crate) use grouped::visit_grouped;

#[cfg(test)]
mod tests;
