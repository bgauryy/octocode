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
