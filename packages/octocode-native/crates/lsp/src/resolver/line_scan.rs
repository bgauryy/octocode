//! The lexical fallback: a symbol found by scanning lines, near a hinted
//! line or across the file, outside comments and string literals.

use super::{DEFAULT_RADIUS, check_budget, hinted_line, line_delta, order_hint_error};
use crate::types::{LspExactPosition, LspResolvedSymbol};
use octocode_engine::error::{Error, Result};
use octocode_engine::text::utf8_offsets::{byte_to_utf16_offset, hide_bom_in_line};
use std::time::Instant;

#[derive(Clone, Copy)]
struct QuoteState {
    in_single: bool,
    in_double: bool,
    in_template: bool,
    template_expr_depth: u32,
    escaped: bool,
}

impl QuoteState {
    fn new() -> Self {
        Self {
            in_single: false,
            in_double: false,
            in_template: false,
            template_expr_depth: 0,
            escaped: false,
        }
    }
}

pub(super) fn scan_near_line(
    lines: &[&str],
    symbol_name: &str,
    line_hint: u32,
    order_hint: usize,
    hash_comments: bool,
) -> Result<LspResolvedSymbol> {
    let target = hinted_line(line_hint);
    let Some(&target_line) = lines.get(target).filter(|_| line_hint > 0) else {
        // The empty text after a final line break is no line of the file.
        let trailing = lines.len() > 1 && lines.last().is_some_and(|line| line.is_empty());
        return Err(Error::new(format!(
            "Line {line_hint} is out of range (file has {})",
            octocode_engine::text::counted(lines.len() - usize::from(trailing), "line", "lines")
        )));
    };

    if let Some(hit) = find_symbol_in_line(target_line, symbol_name, order_hint, hash_comments) {
        return Ok(hit_for(target_line, target, hit, 0));
    }
    if order_hint > 0 {
        let count = (0..)
            .take_while(|index| {
                find_symbol_in_line(target_line, symbol_name, *index, hash_comments).is_some()
            })
            .count();
        if count > 0 {
            return Err(order_hint_error(symbol_name, line_hint, count));
        }
    }

    for offset in 1..=DEFAULT_RADIUS {
        for line_index in [target.checked_sub(offset), target.checked_add(offset)]
            .into_iter()
            .flatten()
        {
            let Some(line) = lines.get(line_index) else {
                continue;
            };
            if let Some(hit) = find_symbol_in_line(line, symbol_name, 0, hash_comments) {
                return Ok(hit_for(
                    line,
                    line_index,
                    hit,
                    line_delta(target, line_index),
                ));
            }
        }
    }

    // Second pass (e.g. JSON keys `"target": ...`): if no unquoted code token
    // matched in the search window, allow quoted strings while still skipping
    // comments.
    if let Some(hit) = find_symbol_in_spans(
        target_line,
        &non_comment_spans(target_line, hash_comments),
        symbol_name,
        order_hint,
    ) {
        return Ok(hit_for(target_line, target, hit, 0));
    }
    for offset in 1..=DEFAULT_RADIUS {
        for line_index in [target.checked_sub(offset), target.checked_add(offset)]
            .into_iter()
            .flatten()
        {
            let Some(line) = lines.get(line_index) else {
                continue;
            };
            if let Some(hit) = find_symbol_in_spans(
                line,
                &non_comment_spans(line, hash_comments),
                symbol_name,
                0,
            ) {
                return Ok(hit_for(
                    line,
                    line_index,
                    hit,
                    line_delta(target, line_index),
                ));
            }
        }
    }

    Err(Error::new(format!(
        "Could not find symbol '{symbol_name}' at or near line {line_hint}"
    )))
}

pub(super) fn scan_whole_file(
    lines: &[&str],
    symbol_name: &str,
    order_hint: usize,
    deadline: Instant,
    hash_comments: bool,
) -> Result<Option<LspResolvedSymbol>> {
    let mut first_match = None;
    for (index, line) in lines.iter().enumerate() {
        check_budget(deadline)?;
        let hint = if first_match.is_none() { order_hint } else { 0 };
        let Some(character) = find_symbol_in_line(line, symbol_name, hint, hash_comments) else {
            continue;
        };
        let hit = hit_for(line, index, character, 0);
        if looks_like_declaration(line, symbol_name) {
            return Ok(Some(hit));
        }
        if first_match.is_none() {
            first_match = Some(hit);
        }
    }
    check_budget(deadline)?;
    Ok(first_match)
}

pub(super) fn hit_for(
    line: &str,
    line_index: usize,
    character: usize,
    line_offset: i32,
) -> LspResolvedSymbol {
    // A leading BOM is invisible to editors and LSP servers: row-0 columns and
    // line text exclude it, exactly as the AST surfaces report them.
    let (line, character) = hide_bom_in_line(line_index, line, character);
    LspResolvedSymbol {
        position: LspExactPosition {
            line: octocode_engine::num::saturating_u32(line_index),
            // `character` arrives as a BYTE offset within `line` (tree-sitter
            // columns and `str::find`/`match_indices` are byte-based). LSP
            // `character` is UTF-16 code units, so convert — otherwise any line
            // with non-ASCII before the symbol mis-positions the cursor.
            character: octocode_engine::num::saturating_u32(byte_to_utf16_offset(line, character)),
        },
        found_at_line: octocode_engine::num::saturating_u32(line_index).saturating_add(1),
        line_offset,
        line_content: line.to_owned(),
        occurrences_on_line: Vec::new(),
    }
}

fn looks_like_declaration(line: &str, symbol_name: &str) -> bool {
    const KEYWORDS: [&str; 14] = [
        "function",
        "class",
        "interface",
        "type",
        "enum",
        "const",
        "let",
        "var",
        "def",
        "struct",
        "fn",
        "trait",
        "func",
        "namespace",
    ];
    let trimmed = line.trim_start();
    KEYWORDS.iter().any(|keyword| {
        trimmed
            .strip_prefix(keyword)
            .map(|rest| contains_word(rest.trim_start_matches([' ', '*', '\t']), symbol_name))
            .unwrap_or(false)
    })
}

pub(super) fn find_symbol_in_line(
    line: &str,
    symbol_name: &str,
    order_hint: usize,
    hash_comments: bool,
) -> Option<usize> {
    let spans = code_spans(line, hash_comments);
    find_symbol_in_spans(line, &spans, symbol_name, order_hint)
}

fn find_symbol_in_spans(
    line: &str,
    spans: &[(usize, usize)],
    symbol_name: &str,
    order_hint: usize,
) -> Option<usize> {
    let mut seen = 0usize;
    for &(start, end) in spans {
        let Some(slice) = line.get(start..end) else {
            continue;
        };
        for (rel, _) in slice.match_indices(symbol_name) {
            let index = start + rel;
            if !octocode_engine::text::is_whole_word(
                line.as_bytes(),
                index,
                index + symbol_name.len(),
            ) {
                continue;
            }
            if seen == order_hint {
                return Some(index);
            }
            seen += 1;
        }
    }
    None
}

/// Byte ranges `(start, end)` within `line` outside comments (`//`, `#`, `--`,
/// inline `/* ... */`), keeping string literals intact as a fallback for
/// string-keyed formats such as JSON.
fn non_comment_spans(line: &str, hash_comments: bool) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut state = QuoteState::new();
    let mut in_block_comment = false;
    let mut span_start: Option<usize> = Some(0);
    let mut iter = line.char_indices().peekable();

    let close_span = |spans: &mut Vec<(usize, usize)>, start: &mut Option<usize>, end: usize| {
        if let Some(s) = start.take()
            && s < end
        {
            spans.push((s, end));
        }
    };

    while let Some((index, ch)) = iter.next() {
        if in_block_comment {
            if ch == '*' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                let Some((slash_idx, _)) = iter.next() else {
                    break;
                };
                in_block_comment = false;
                span_start = Some(slash_idx + 1);
            }
            continue;
        }
        let in_string = state.in_single || state.in_double || state.in_template;
        if in_string {
            if state.escaped {
                state.escaped = false;
                continue;
            }
            if ch == '\\' {
                state.escaped = true;
                continue;
            }
            if (state.in_single && ch == '\'')
                || (state.in_double && ch == '"')
                || (state.in_template && ch == '`')
            {
                state.in_single = false;
                state.in_double = false;
                state.in_template = false;
            }
            continue;
        }
        if ch == '/' {
            if iter.peek().is_some_and(|(_, next)| *next == '/') {
                close_span(&mut spans, &mut span_start, index);
                return spans;
            }
            if iter.peek().is_some_and(|(_, next)| *next == '*') {
                close_span(&mut spans, &mut span_start, index);
                let _ = iter.next();
                in_block_comment = true;
                continue;
            }
        }
        if hash_comments && ch == '#' && !is_non_comment_hash(line, index) {
            close_span(&mut spans, &mut span_start, index);
            return spans;
        }
        if ch == '-'
            && iter.peek().is_some_and(|(_, next)| *next == '-')
            && is_dash_line_comment(line, index)
        {
            close_span(&mut spans, &mut span_start, index);
            return spans;
        }
        if ch == '\'' {
            state.in_single = true;
        } else if ch == '"' {
            state.in_double = true;
        } else if ch == '`' {
            state.in_template = true;
        }
    }
    if !in_block_comment {
        close_span(&mut spans, &mut span_start, line.len());
    }
    spans
}

fn contains_word(text: &str, word: &str) -> bool {
    octocode_engine::text::whole_word_starts(text, word)
        .next()
        .is_some()
}

/// Whether `#` at `index` in `line` starts a C/C++ preprocessor directive or a
/// Rust attribute (`#[...]`, `#![...]`) rather than a `#` line comment
/// (Python, Ruby, PHP, Shell, YAML).
fn is_non_comment_hash(line: &str, index: usize) -> bool {
    let before = line.get(..index).unwrap_or_default().trim();
    if !before.is_empty() {
        return false;
    }
    let after = line.get(index + 1..).unwrap_or_default();
    if after.starts_with('[') || after.starts_with('!') {
        return true;
    }
    let trimmed = after.trim_start();
    const DIRECTIVES: [&str; 12] = [
        "include", "define", "undef", "ifdef", "ifndef", "if", "elif", "else", "endif", "pragma",
        "error", "warning",
    ];
    DIRECTIVES.iter().any(|directive| {
        trimmed.strip_prefix(directive).is_some_and(|rest| {
            rest.is_empty()
                || !rest
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        })
    })
}

/// Whether `--` at `index` in `line` looks like a Lua/SQL/Haskell line comment
/// rather than a C/JS decrement operator (`x--` or `--x`).
fn is_dash_line_comment(line: &str, index: usize) -> bool {
    let prev = line.get(..index).and_then(|s| s.chars().next_back());
    let next = line.get(index + 2..).and_then(|s| s.chars().next());
    let prev_ident =
        prev.is_some_and(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | ')' | ']'));
    let next_ident = next.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    !prev_ident && !next_ident
}

/// Byte ranges `(start, end)` within `line` that contain code rather than
/// string literals (`'...'`, `"..."`, `` `...` `` outside `${...}`), line
/// comments (`//`, `#`, `--`), or inline block comments (`/* ... */`).
fn code_spans(line: &str, hash_comments: bool) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut state = QuoteState::new();
    let mut in_block_comment = false;
    let mut span_start: Option<usize> = Some(0);
    let mut iter = line.char_indices().peekable();

    let close_span = |spans: &mut Vec<(usize, usize)>, start: &mut Option<usize>, end: usize| {
        if let Some(s) = start.take()
            && s < end
        {
            spans.push((s, end));
        }
    };

    while let Some((index, ch)) = iter.next() {
        if in_block_comment {
            if ch == '*' && iter.peek().is_some_and(|(_, next)| *next == '/') {
                let Some((slash_idx, _)) = iter.next() else {
                    break;
                };
                in_block_comment = false;
                span_start = Some(slash_idx + 1);
            }
            continue;
        }
        let in_string = state.in_single
            || state.in_double
            || (state.in_template && state.template_expr_depth == 0);
        if in_string {
            if state.escaped {
                state.escaped = false;
                continue;
            }
            if ch == '\\' {
                state.escaped = true;
                continue;
            }
            if state.in_template && ch == '$' && iter.peek().is_some_and(|(_, next)| *next == '{') {
                let Some((brace_idx, _)) = iter.next() else {
                    break;
                };
                state.template_expr_depth = 1;
                span_start = Some(brace_idx + 1);
                continue;
            }
            if (state.in_single && ch == '\'')
                || (state.in_double && ch == '"')
                || (state.in_template && ch == '`')
            {
                state.in_single = false;
                state.in_double = false;
                state.in_template = false;
                span_start = Some(index + ch.len_utf8());
            }
            continue;
        }
        if state.template_expr_depth > 0 {
            if ch == '{' {
                state.template_expr_depth += 1;
                continue;
            }
            if ch == '}' {
                state.template_expr_depth -= 1;
                if state.template_expr_depth == 0 {
                    close_span(&mut spans, &mut span_start, index);
                }
                continue;
            }
        }
        if ch == '/' {
            if iter.peek().is_some_and(|(_, next)| *next == '/') {
                close_span(&mut spans, &mut span_start, index);
                return spans;
            }
            if iter.peek().is_some_and(|(_, next)| *next == '*') {
                close_span(&mut spans, &mut span_start, index);
                let _ = iter.next();
                in_block_comment = true;
                continue;
            }
        }
        if hash_comments && ch == '#' && !is_non_comment_hash(line, index) {
            close_span(&mut spans, &mut span_start, index);
            return spans;
        }
        if ch == '-'
            && iter.peek().is_some_and(|(_, next)| *next == '-')
            && is_dash_line_comment(line, index)
        {
            close_span(&mut spans, &mut span_start, index);
            return spans;
        }
        if ch == '\'' {
            close_span(&mut spans, &mut span_start, index);
            state.in_single = true;
        } else if ch == '"' {
            close_span(&mut spans, &mut span_start, index);
            state.in_double = true;
        } else if ch == '`' {
            close_span(&mut spans, &mut span_start, index);
            state.in_template = true;
        }
    }
    if !in_block_comment {
        close_span(&mut spans, &mut span_start, line.len());
    }
    spans
}
