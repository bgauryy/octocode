//! Which Rust expression macros have arguments the graph reads as code,
//! and queueing a macro call's body for that re-read.
//!
//! A macro's token tree is flat tokens to tree-sitter, so a call inside
//! `ready!(poll_proceed(cx))` is no call node. Re-parsing a body is only
//! sound when the macro evaluates its arguments as expressions in place:
//! a DSL (`async_assert_fn!(f(&str): Send)`), a pattern (`matches!(x,
//! Foo(_))`) or code generation (`quote!`) re-parses into clean call nodes
//! that are no calls. So only macros known to forward their arguments are
//! admitted, by name and crate: std/core's, `tokio`/`futures` `join!`, and
//! serde_json's `json!`, whose values are expressions; every other macro
//! keeps its flat body.

use tree_sitter::Node;

use super::GraphAccumulator;
use super::macro_bodies::record_macro_body;
use super::positions::NodePositions;
use super::walk::{RustNodeContext, is_item_level};
use crate::signatures::nodes::node_text;
use octocode_engine::graph::GraphParseAssessment;

/// How an admitted macro's arguments are read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MacroArgs {
    /// Every argument is an expression evaluated in place (`assert_eq!`,
    /// `println!`, `vec!`, `ready!`).
    Forwarding,
    /// Only the first argument is an expression; the rest is a pattern and
    /// guard (`matches!(scrutinee, Pattern if guard)`).
    Scrutinee,
    /// A JSON literal whose values are expressions (`json!({"k": f(x)})`):
    /// read with its keys blanked and its object braces as brackets
    /// ([`json_shaped`]).
    Json,
}

/// Paths an admitted macro may be spelled under: bare (a prelude or `use`d
/// name) or through the crate that defines it.
const QUALIFIERS: &[&str] = &[
    "",
    "std",
    "core",
    "alloc",
    "std::task",
    "core::task",
    "futures",
    "futures_core",
    "futures_util",
];

/// The std/core macros that evaluate their expression arguments in place.
const FORWARDING: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "dbg",
    "print",
    "println",
    "eprint",
    "eprintln",
    "format",
    "format_args",
    "write",
    "writeln",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "vec",
    "ready",
    "try_ready",
];

const SCRUTINEE: &[&str] = &["matches", "assert_matches", "debug_assert_matches"];

/// Each admitted family: the crates it may be spelled through, its names,
/// and how its arguments are read. `join!` and `try_join!` await each
/// argument expression in place; `json!` evaluates its values.
const FAMILIES: &[(&[&str], &[&str], MacroArgs)] = &[
    (QUALIFIERS, FORWARDING, MacroArgs::Forwarding),
    (QUALIFIERS, SCRUTINEE, MacroArgs::Scrutinee),
    (
        &["", "tokio", "futures", "futures_util"],
        &["join", "try_join"],
        MacroArgs::Forwarding,
    ),
    (&["", "serde_json"], &["json"], MacroArgs::Json),
];

/// Nesting bound for expression macros inside expression macros.
pub(super) const MAX_MACRO_DEPTH: usize = 16;

/// How the macro spelled `path` (`ready`, `std::task::ready`, `::std::vec`)
/// reads its arguments; `None` for a macro whose arguments stay opaque.
pub(super) fn admit(path: &str) -> Option<MacroArgs> {
    let path = path.strip_prefix("::").unwrap_or(path);
    let (qualifier, name) = path.rsplit_once("::").unwrap_or(("", path));
    FAMILIES
        .iter()
        .find(|(qualifiers, names, _)| qualifiers.contains(&qualifier) && names.contains(&name))
        .map(|(_, _, args)| *args)
}

/// `text` (a file prefix ending at a `json!` body that starts at `start`)
/// with the body read as one Rust expression, byte for byte the same length:
/// each JSON object key and its `:` become spaces, and JSON object braces
/// become brackets, so `{"k": f(x), "j": [g()]}` reads as
/// `[     f(x),      [g()]]`.
///
/// Rust char literals (`'"'`), raw strings (`r#"..."#`), comments, and nested
/// Rust struct literals or block expressions (`Foo { a: f() }`, `{ let x = g(); x }`)
/// are preserved untouched so their `{`/`}` and `"` are never corrupted.
pub(super) fn json_shaped(text: &str, start: usize) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    // Stack of open `{`: `true` if rewritten as a JSON object `[`, `false` if
    // kept as a Rust struct/block `{`.
    let mut brace_is_json: Vec<bool> = Vec::new();
    let mut i = start;
    while i < bytes.len() {
        let in_rust_brace = brace_is_json.last().copied() == Some(false);
        // Line and block comments.
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        // Raw strings: `r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`.
        if let Some(raw_end) = rust_raw_string_end(bytes, i) {
            i = raw_end;
            continue;
        }
        // Rust char literal (`'"'`, `'\''`, `'a'`, `'\n'`), distinguishing
        // lifetimes (`'a` without closing `'`).
        if bytes[i] == b'\''
            && let Some(char_end) = rust_char_literal_end(bytes, i)
        {
            i = char_end;
            continue;
        }
        match bytes[i] {
            b'"' => {
                let end = string_end(bytes, i);
                if !in_rust_brace && brace_is_json.last().copied() == Some(true) {
                    let mut after = end;
                    while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                        after += 1;
                    }
                    if bytes.get(after) == Some(&b':') && bytes.get(after + 1) != Some(&b':') {
                        for byte in &mut out[i..=after] {
                            if *byte != b'\n' {
                                *byte = b' ';
                            }
                        }
                        i = after + 1;
                        continue;
                    }
                }
                i = end;
            }
            b'{' => {
                let is_json = !in_rust_brace && looks_like_json_object(bytes, i);
                if is_json {
                    out[i] = b'[';
                }
                brace_is_json.push(is_json);
                i += 1;
            }
            b'}' => {
                if brace_is_json.pop() == Some(true) {
                    out[i] = b']';
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    // Only whole keys and ASCII braces changed: still UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Whether `{` at `open` opens a JSON object (empty `{}` or first non-ws token
/// is a double-quoted key followed by `:`) rather than a Rust struct literal
/// (`Foo { a: 1 }`) or Rust block (`{ let x = 1; x }`).
fn looks_like_json_object(bytes: &[u8], open: usize) -> bool {
    // A `{` preceded by an identifier, `>`, or `)` is a Rust struct literal or
    // block (`Foo { ... }`, `if cond { ... }`), never a JSON object.
    let mut prev = open;
    while prev > 0 && bytes[prev - 1].is_ascii_whitespace() {
        prev -= 1;
    }
    if prev > 0 {
        let before = bytes[prev - 1];
        if before.is_ascii_alphanumeric() || matches!(before, b'_' | b'>' | b')') {
            return false;
        }
    }
    let mut at = open + 1;
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    match bytes.get(at) {
        Some(b'}') => true,
        Some(b'"') => {
            let end = string_end(bytes, at);
            let mut after = end;
            while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                after += 1;
            }
            bytes.get(after) == Some(&b':') && bytes.get(after + 1) != Some(&b':')
        }
        _ => false,
    }
}

/// If `bytes[start..]` starts a Rust raw string (`r"..."`, `r#"..."#`,
/// `br#"..."#`, `cr#"..."#`), return the byte index right after its closing
/// delimiter.
fn rust_raw_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let prev_is_ident =
        start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
    if prev_is_ident {
        return None;
    }
    let mut i = start;
    if matches!(bytes.get(i), Some(b'b' | b'c')) && bytes.get(i + 1) == Some(&b'r') {
        i += 2;
    } else if bytes.get(i) == Some(&b'r') {
        i += 1;
    } else {
        return None;
    }
    let mut hashes = 0usize;
    while bytes.get(i) == Some(&b'#') {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut count = 0usize;
            while count < hashes && bytes.get(i + 1 + count) == Some(&b'#') {
                count += 1;
            }
            if count == hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += 1;
    }
    Some(bytes.len())
}

/// If `bytes[start..]` starts a Rust character literal (`'a'`, `'"'`, `'\''`,
/// `'\x7f'`, `'\u{1234}'`) rather than a lifetime (`'a`), return the index just
/// past its closing `'`.
fn rust_char_literal_end(bytes: &[u8], start: usize) -> Option<usize> {
    if bytes.get(start) != Some(&b'\'') {
        return None;
    }
    let next = *bytes.get(start + 1)?;
    if next == b'\\' {
        let mut i = start + 2;
        if i < bytes.len() {
            i += 1;
        }
        let limit = (start + 16).min(bytes.len());
        while i < limit {
            if bytes[i] == b'\'' {
                return Some(i + 1);
            }
            if bytes[i] == b'\n' {
                return None;
            }
            i += 1;
        }
        return None;
    }
    // Single scalar char literal (1..=4 UTF-8 bytes) followed immediately by `'`.
    let rest = std::str::from_utf8(bytes.get(start + 1..)?).ok()?;
    let ch = rest.chars().next()?;
    let close = start + 1 + ch.len_utf8();
    (bytes.get(close) == Some(&b'\'')).then_some(close + 1)
}

/// The index just past the string literal opening at `start` (its escapes
/// skipped), or the end of `bytes` for an unterminated one.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// Whether a bare macro name of `chain` is also a name this file binds to
/// another macro (`declared`: its `macro_rules!` names and the local names
/// of its [`foreign_use`]s): that macro, not the std one, would expand there.
pub(super) fn shadowed<'a>(chain: &[String], mut declared: impl Iterator<Item = &'a str>) -> bool {
    let bare = chain
        .iter()
        .filter(|path| !path.contains("::"))
        .collect::<Vec<_>>();
    !bare.is_empty() && declared.any(|name| bare.iter().any(|path| path.as_str() == name))
}

/// Whether a `use` of `specifier` may bind a macro other than an admitted
/// std one under its local name: `use my_ready as ready`, `use
/// crate::m::ready`, `use pretty_assertions::assert_eq`.
pub(super) fn foreign_use(specifier: &str) -> bool {
    admit(specifier).is_none()
}

/// Queue a Rust macro call's body for re-reading. Only item-level macro
/// calls can generate `mod`/`use` items; their bodies are re-read as items.
/// Elsewhere only an admitted expression macro's arguments are re-read, for
/// the calls they hold ([`admit`]); a body re-parses clean
/// on its own, so it carries the recovery its macro call sits in.
pub(super) fn record_rust_macro(
    node: Node<'_>,
    ancestors: &[Node<'_>],
    content: &str,
    line_index: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
    active_decl: Option<&str>,
    active_name: Option<&str>,
    rust: &RustNodeContext<'_>,
) {
    let container = || {
        active_decl
            .zip(active_name)
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
    };
    if acc.macro_chain.is_none() && is_item_level(node) {
        record_macro_body(node, acc, container(), rust.module_scope, None);
        return;
    }
    if acc.declarations_only || acc.macro_chain.as_ref().map_or(0, Vec::len) >= MAX_MACRO_DEPTH {
        return;
    }
    let Some(path) = node
        .child_by_field_name("macro")
        .and_then(|name| node_text(name, content))
        .map(|text| text.split_whitespace().collect::<String>())
    else {
        return;
    };
    if let Some(args) = admit(&path) {
        let recovered = acc.macro_recovered.clone().or_else(|| {
            let assessment = super::validity::assess(node, ancestors, line_index);
            matches!(assessment, GraphParseAssessment::Recovered { .. }).then_some(assessment)
        });
        record_macro_body(
            node,
            acc,
            container(),
            rust.module_scope,
            Some((path, args, recovered)),
        );
    }
}

#[cfg(test)]
mod tests;
