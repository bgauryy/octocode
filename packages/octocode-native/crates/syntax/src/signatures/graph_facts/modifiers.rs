//! The modifiers a declaration's header writes ([`GraphModifier`]), read
//! from its keyword tokens: no text is compared, so a word in a name, a type
//! or a body is never one.

use crate::signatures::node_kinds::kind_of;
use octocode_engine::graph::GraphModifier;
use tree_sitter::Node;

/// The nodes that group a header's modifier tokens: Java and Scala
/// `modifiers`, C# `modifier`, Rust `function_modifiers`, C-family
/// `storage_class_specifier`.
const GROUPS: [&str; 4] = [
    "modifiers",
    "modifier",
    "function_modifiers",
    "storage_class_specifier",
];

/// The modifiers of the declaration `node`, whose header is `written` (the
/// field declaration of a data member, else `node`), in [`GraphModifier`]
/// order. A name bound to a function value (`const f = async () => ..`)
/// takes the function's.
pub(super) fn written(node: Node<'_>, written: Node<'_>) -> Vec<GraphModifier> {
    let mut found = Vec::new();
    tokens(written, true, &mut found);
    if let Some(value) = node.child_by_field_name("value")
        && matches!(
            kind_of(value),
            "arrow_function" | "function_expression" | "generator_function"
        )
    {
        tokens(value, false, &mut found);
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// Collects the modifier tokens directly under `node`, and those its
/// [`GROUPS`] hold when `grouped`.
fn tokens(node: Node<'_>, grouped: bool, found: &mut Vec<GraphModifier>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.is_named() {
            if grouped && GROUPS.contains(&kind_of(child)) {
                tokens(child, false, found);
            }
        } else if let Some(modifier) = modifier(kind_of(child), kind_of(node)) {
            found.push(modifier);
        }
    }
}

/// The modifier the token `token` writes on a node of kind `holder`. `get`,
/// `set` and `*` are modifiers of a JS/TS member or function alone.
fn modifier(token: &str, holder: &str) -> Option<GraphModifier> {
    let member = matches!(
        holder,
        "method_definition" | "method_signature" | "abstract_method_signature"
    );
    let function = member
        || matches!(
            holder,
            "generator_function" | "generator_function_declaration"
        );
    match token {
        "static" => Some(GraphModifier::Static),
        "abstract" => Some(GraphModifier::Abstract),
        "async" => Some(GraphModifier::Async),
        "*" if function => Some(GraphModifier::Generator),
        "get" if member => Some(GraphModifier::Getter),
        "set" if member => Some(GraphModifier::Setter),
        _ => None,
    }
}
