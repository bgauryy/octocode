//! Metavariable and capture-name recognition for structural patterns.
//!
//! Pure, leaf-level recognizers that turn tree-sitter nodes and raw pattern
//! text into metavar/capture information (`$X`, `$_`, `$$$BODY`, `<$X>` (JSX),
//! `$K: $V`). The match pipeline calls into these; they never depend on the
//! pipeline's own state (`CompiledPattern`, `CaptureEnv`, `CandidatePlan`,
//! `ExecutionError`), only on the shared node/text helpers and the `Expando`
//! leading-character rules.

use tree_sitter::Node;

use super::{named_children, node_text};
use crate::structural::language::Expando;

/// `<$T>`: capture a JSX element's tag name. Only compiled as a special
/// pattern for grammars with JSX nodes (see `CompiledPattern::new`).
pub(super) fn tag_name_capture(pattern: &str) -> Option<&str> {
    let inner = pattern.trim().strip_prefix("<$")?.strip_suffix('>')?;
    is_capture_name(inner).then_some(inner)
}

/// `$K: $V`: capture a mapping pair's key and value.
pub(super) fn key_value_pair_capture(pattern: &str) -> Option<(&str, &str)> {
    let (left, right) = pattern.trim().split_once(':')?;
    Some((
        capture_name_from_token(left.trim())?,
        capture_name_from_token(right.trim())?,
    ))
}

fn capture_name_from_token(token: &str) -> Option<&str> {
    let name = token.strip_prefix('$')?;
    is_capture_name(name).then_some(name)
}

/// Mask of children in `pattern_children` that may match zero candidate nodes:
/// every `$$$` (`Multi` / `IgnoredMulti`) and every contiguous run of unnamed
/// (`!node.is_named()`) siblings directly before or after one.
pub(super) fn optional_multi_siblings(
    pattern_children: &[Node<'_>],
    source: &str,
    expando: Expando,
) -> Vec<bool> {
    let is_multi = |node: Node<'_>| {
        matches!(
            meta_from_node(node, source, expando),
            Some(MetaVar::Multi(_) | MetaVar::IgnoredMulti)
        )
    };
    let mut after_multi = false;
    let mut optional = vec![false; pattern_children.len()];
    for (idx, node) in pattern_children.iter().enumerate() {
        if is_multi(*node) {
            optional[idx] = true;
            after_multi = true;
            let mut back = idx;
            while back > 0 && !pattern_children[back - 1].is_named() {
                back -= 1;
                optional[back] = true;
            }
        } else if after_multi && !node.is_named() {
            optional[idx] = true;
        } else {
            after_multi = false;
        }
    }
    optional
}

/// The fewest candidate children `pattern_children` can match: a `$$$` takes
/// none, and punctuation spelled directly before or after one is optional.
pub(super) fn minimum_candidate_nodes(
    pattern_children: &[Node<'_>],
    source: &str,
    expando: Expando,
) -> usize {
    optional_multi_siblings(pattern_children, source, expando)
        .into_iter()
        .filter(|is_opt| !*is_opt)
        .count()
}

/// A recognized metavariable; names borrow the pattern source.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum MetaVar<'a> {
    Single(&'a str),
    Multi(Option<&'a str>),
    IgnoredSingle,
    IgnoredMulti,
}

/// C++ can parse `{ $$$BODY }` after a function declarator as an initializer
/// list, at the pattern root or nested (`template <...> void f() { $$$B }`
/// wraps the declaration in a `template_declaration`). Returns the end offset
/// of every such sole-capture body, in source order: a statement terminator
/// there disambiguates it. Ordinary variable initializers and concrete
/// expression lists stay untouched.
pub(super) fn ambiguous_function_body_captures(
    root: Node<'_>,
    source: &str,
    expando: Expando,
) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if let Some(offset) = ambiguous_function_body_capture(node, source, expando) {
            offsets.push(offset);
        }
        pending.extend(named_children(node));
    }
    offsets.sort_unstable();
    offsets
}

fn ambiguous_function_body_capture(
    root: Node<'_>,
    source: &str,
    expando: Expando,
) -> Option<usize> {
    if root.kind() != "declaration" {
        return None;
    }
    let initializer = root.child_by_field_name("declarator")?;
    if initializer.kind() != "init_declarator"
        || initializer.child_by_field_name("declarator")?.kind() != "function_declarator"
    {
        return None;
    }
    let body = initializer.child_by_field_name("value")?;
    if body.kind() != "initializer_list" {
        return None;
    }
    let named = named_children(body);
    let [capture] = named.as_slice() else {
        return None;
    };
    matches!(
        meta_from_node(*capture, source, expando),
        Some(MetaVar::Multi(_) | MetaVar::IgnoredMulti)
    )
    .then_some(capture.end_byte())
}

/// Recover a metavariable from the grammar-specific expando prefix inserted
/// during pattern preprocessing.
pub(super) fn meta_from_node<'s>(
    node: Node<'_>,
    source: &'s str,
    expando: Expando,
) -> Option<MetaVar<'s>> {
    // A `$$$` the grammar parsed as a statement or field: the node wraps the
    // capture, with its terminator when the pattern needed one to parse.
    let text = node_text(node, source);
    if node.kind() == "expression_statement" || text.ends_with(';') {
        let named = named_children(node);
        if let [capture] = named.as_slice() {
            let meta = meta_from_text(node_text(*capture, source), expando);
            if matches!(meta, Some(MetaVar::Multi(_) | MetaVar::IgnoredMulti)) {
                return meta;
            }
        }
    }
    meta_from_text(text, expando)
}

/// `source` with a `;` after each `$$$` capture at a member or statement
/// position: at the end of a `{ }` block or before the next item. A capture in
/// a list (before `)`, `,`, `]`) stays as it is.
pub(super) fn terminate_block_captures(source: &str, expando: Expando) -> Option<String> {
    let mut out = String::with_capacity(source.len() + 1);
    let mut changed = false;
    let mut rest = source;
    while let Some((before, after)) = expando.split_multi(rest) {
        out.push_str(before);
        let name_len = after
            .find(|ch: char| !(ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit()))
            .unwrap_or(after.len());
        let (name, tail) = after.split_at(name_len);
        expando.push_multi(&mut out);
        out.push_str(name);
        let trimmed = tail.trim_start();
        if trimmed.starts_with(|ch: char| {
            ch == '}' || ch == '@' || ch.is_alphabetic() || expando.matches_leading(ch)
        }) || expando.starts_with_sigil(trimmed)
        {
            out.push(';');
            changed = true;
        }
        rest = tail;
    }
    out.push_str(rest);
    changed.then_some(out)
}

fn meta_from_text(text: &str, expando: Expando) -> Option<MetaVar<'_>> {
    let (is_multi, rest) = expando.strip(text)?;
    match (is_multi, rest) {
        (false, "_") => Some(MetaVar::IgnoredSingle),
        (false, name) if is_capture_name(name) => Some(MetaVar::Single(name)),
        (true, "") => Some(MetaVar::IgnoredMulti),
        (true, name) if is_capture_name(name) => Some(MetaVar::Multi(Some(name))),
        _ => None,
    }
}

pub(super) fn is_capture_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch == '_' || ch.is_ascii_uppercase() || ch.is_ascii_digit())
}
