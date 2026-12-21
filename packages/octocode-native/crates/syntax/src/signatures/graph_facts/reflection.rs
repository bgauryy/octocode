//! Reflective type loads: Java `Class.forName("a.B")`, C# `Type.GetType("A.B")`
//! and `Activator.CreateInstance("asm", "A.B")`. A string literal names the
//! type, so the call is also a `reflects` fact whose callee is that name; an
//! argument built at run time names nothing.

use crate::signatures::node_kinds::kind_of;
use crate::signatures::nodes::node_text;
use tree_sitter::Node;

/// The call kind of a reflective load fact.
pub(super) const REFLECTS: &str = "reflects";

/// Which argument of a loader holds the type name.
fn type_argument(callee: &str, ext: &str) -> Option<usize> {
    let (receiver, name) = callee.rsplit_once('.')?;
    let receiver = receiver.rsplit('.').next().unwrap_or(receiver);
    match (ext, receiver, name) {
        ("java", "Class", "forName") | ("cs", "Type", "GetType") => Some(0),
        ("cs", "Activator", "CreateInstance") => Some(1),
        _ => None,
    }
}

/// The type name a reflective loader call spells as a string literal.
pub(super) fn loaded_type(
    call: Node<'_>,
    callee: &str,
    ext: &str,
    content: &str,
) -> Option<String> {
    let index = type_argument(callee, ext)?;
    let arguments = call.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let argument = arguments
        .named_children(&mut cursor)
        .filter(|child| kind_of(*child) != "comment")
        .nth(index)?;
    // C# wraps each value in an `argument` node.
    let value = if kind_of(argument) == "argument" {
        argument.named_child(0)?
    } else {
        argument
    };
    if kind_of(value) != "string_literal" {
        return None;
    }
    let text = node_text(value, content)?;
    let name = text.strip_prefix('"')?.strip_suffix('"')?;
    (!name.is_empty() && !name.contains('\\')).then(|| name.to_owned())
}
