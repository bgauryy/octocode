//! Assembly facts: a branch belongs to the label above it, `.globl` and
//! `.global` export labels, and `.include "file"` is an import.

use super::GraphAccumulator;
use super::positions::NodePositions;
use crate::signatures::node_kinds::kind_of;
use crate::signatures::nodes::{clean_specifier, node_text};
use std::collections::HashSet;
use tree_sitter::Node;

/// The assembly grammar's extensions (the registry's list; `.inc` is shared
/// with LLVM, PHP and BitBake, so it is not assembly).
pub(super) fn is_asm(extension: &str) -> bool {
    matches!(extension, "asm" | "assembly" | "s")
}

/// The id and name of the label declared last: assembly has no bodies, so
/// the instructions after a label are its own.
pub(super) fn preceding_label(acc: &GraphAccumulator) -> Option<(String, String)> {
    if !is_asm(&acc.ext) {
        return None;
    }
    acc.declarations
        .iter()
        .rev()
        .find(|declaration| declaration.kind == "label")
        .map(|declaration| (declaration.id.clone(), declaration.name.clone()))
}

/// The directive a `meta` node writes (`.include`, `.globl`), lowercase.
fn directive<'c>(node: Node<'_>, content: &'c str) -> Option<&'c str> {
    node_text(node.child_by_field_name("kind")?, content)
}

/// `.include "a.inc"`: an import relative to this file.
pub(super) fn collect_include(
    node: Node<'_>,
    content: &str,
    line_index: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
) {
    if !directive(node, content).is_some_and(|name| name.eq_ignore_ascii_case(".include")) {
        return;
    }
    let mut cursor = node.walk();
    let Some(specifier) = node
        .named_children(&mut cursor)
        .find(|child| kind_of(child) == "string")
        .and_then(|string| node_text(string, content))
        .and_then(clean_specifier)
    else {
        return;
    };
    super::imports::push_language_import(
        acc,
        specifier,
        line_index.range(node).start.line + 1,
        "include",
        None,
        None,
        "c-relative",
    );
}

/// Marks every label a `.globl`/`.global` directive names as exported: the
/// symbol other files link. Other labels stay in their file.
pub(super) fn export_globals(root: Node<'_>, content: &str, acc: &mut GraphAccumulator) {
    let mut cursor = root.walk();
    let mut globals = HashSet::new();
    for meta in root
        .named_children(&mut cursor)
        .filter(|child| kind_of(child) == "meta")
    {
        if !directive(meta, content).is_some_and(|name| {
            name.eq_ignore_ascii_case(".globl") || name.eq_ignore_ascii_case(".global")
        }) {
            continue;
        }
        let mut inner = meta.walk();
        globals.extend(
            meta.named_children(&mut inner)
                .filter(|child| kind_of(child) == "ident")
                .filter_map(|ident| node_text(ident, content))
                .map(|name| name.trim().to_owned()),
        );
    }
    for declaration in &mut acc.declarations {
        if declaration.kind == "label" && globals.contains(&declaration.name) {
            declaration.exported = true;
            if !acc.exports.iter().any(|export| {
                export.export_kind == "language-public"
                    && export.name == declaration.name
                    && export.line == declaration.line
            }) {
                acc.exports.push(octocode_engine::graph::GraphFactExport {
                    id: format!("export:{}:{}", declaration.name, declaration.line),
                    name: declaration.name.clone(),
                    line: declaration.line,
                    export_kind: "language-public".to_owned(),
                    local_name: Some(declaration.name.clone()),
                    source: None,
                });
            }
        }
    }
}
