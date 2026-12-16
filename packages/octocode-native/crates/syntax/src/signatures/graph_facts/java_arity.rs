//! Read list structure, never commas in rendered source. Nested expressions,
//! annotations and comments do not change the number of parameters/arguments.
use octocode_engine::graph::GraphArity;
use tree_sitter::Node;

pub(super) fn declaration(node: Node<'_>, extension: &str) -> Option<GraphArity> {
    if extension != "java"
        || !matches!(
            node.kind(),
            "method_declaration" | "constructor_declaration"
        )
    {
        return None;
    }
    let list = node.child_by_field_name("parameters")?;
    if list.kind() != "formal_parameters" || list.has_error() || list.is_missing() {
        return None;
    }
    let mut arity = GraphArity {
        required: 0,
        variadic: false,
    };
    let mut cursor = list.walk();
    for child in list
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
    {
        match child.kind() {
            "receiver_parameter" if arity.required == 0 && !arity.variadic => {}
            "formal_parameter" if !arity.variadic => arity.required += 1,
            "spread_parameter" if !arity.variadic => arity.variadic = true,
            _ => return None,
        }
    }
    Some(arity)
}

pub(super) fn invocation(node: Node<'_>, extension: &str) -> Option<u32> {
    if extension != "java" || node.kind() != "method_invocation" {
        return None;
    }
    let list = node.child_by_field_name("arguments")?;
    if list.kind() != "argument_list" || list.has_error() || list.is_missing() {
        return None;
    }
    let mut cursor = list.walk();
    u32::try_from(
        list.named_children(&mut cursor)
            .filter(|child| !child.is_extra())
            .count(),
    )
    .ok()
}

/// tree-sitter-java can consume the last parameter as ERROR when an annotation
/// belongs to the ellipsis (Object @Nullable ... args). Only mask a marker
/// in that exact position inside a recovered formal parameter list. Reparse
/// once with the original deadline. All spans and extracted text still refer
/// to the original source. Other syntax errors retain their normal assessment.
pub(super) fn annotated_spread_source(tree: &tree_sitter::Tree, text: &str) -> Option<String> {
    if !tree.root_node().has_error() || !text.contains("...") {
        return None;
    }
    static MARKER: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"[$\w>\]]\s+(@[a-zA-Z_$][\w$]*(?:\.[a-zA-Z_$][\w$]*)*)\s*\.\.\.\s*[a-zA-Z_$][\w$]*\s*$").ok()
    });
    let mut pending = vec![tree.root_node()];
    let mut cursor = tree.walk();
    let mut masked = None;
    while let Some(node) = pending.pop() {
        for child in node
            .named_children(&mut cursor)
            .filter(tree_sitter::Node::has_error)
        {
            if node.kind() == "formal_parameters"
                && child.is_error()
                && child.next_named_sibling().is_none()
                && let Some(capture) = MARKER.as_ref()?.captures(text.get(child.byte_range())?)
                && let Some(marker) = capture.get(1)
            {
                let start = child.start_byte() + marker.start();
                let end = child.start_byte() + marker.end();
                let bytes = masked.get_or_insert_with(|| text.as_bytes().to_vec());
                bytes.get_mut(start..end)?.fill(b' ');
            } else {
                pending.push(child);
            }
        }
    }
    String::from_utf8(masked?).ok()
}
