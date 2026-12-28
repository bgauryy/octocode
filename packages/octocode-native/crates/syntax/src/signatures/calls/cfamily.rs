//! The C++/CUDA callee label: the names a call is looked up by, without the
//! template arguments that only select a specialization (`f<A, B>(x)` calls
//! `f`), and with `->` member access written as `.` like every other member
//! call (`p->run()` and `(*p).run()` are `p.run`).
//!
//! Evaluated iteratively over an explicit heap stack with zero call-stack
//! recursion and no arbitrary nesting depth ceiling.

use tree_sitter::Node;

use super::node_text;

/// `(label, name token)` of the `function` of a C++/CUDA `call_expression`,
/// or `None` when the callee is no name path (a parenthesized or indexed
/// expression), which the ordinary label then spells.
pub(super) fn callee<'tree>(function: Node<'tree>, content: &str) -> Option<(String, Node<'tree>)> {
    label(function, content)
}

/// The name path `node` spells (`util::Widget` for `util::Widget<T>`), or
/// `None` when it is no name path.
pub(in crate::signatures) fn written_path(node: Node<'_>, content: &str) -> Option<String> {
    label(node, content).map(|(path, _)| path)
}

enum Work<'tree> {
    Eval(Node<'tree>),
    LeadingScope,
    JoinQualified,
    JoinField,
}

fn label<'tree>(root: Node<'tree>, content: &str) -> Option<(String, Node<'tree>)> {
    let mut work = Vec::with_capacity(8);
    let mut vals: Vec<(String, Node<'tree>)> = Vec::with_capacity(4);
    work.push(Work::Eval(root));

    while let Some(step) = work.pop() {
        match step {
            Work::Eval(mut cur) => {
                loop {
                    if cur.is_missing() || cur.has_error() {
                        return None;
                    }
                    match cur.kind() {
                        "template_function" | "template_method" | "template_type" => {
                            cur = cur.child_by_field_name("name")?;
                        }
                        _ => break,
                    }
                }
                match cur.kind() {
                    "identifier"
                    | "field_identifier"
                    | "namespace_identifier"
                    | "type_identifier"
                    | "this" => {
                        let text = node_text(cur, content).filter(|text| !text.is_empty())?;
                        vals.push((text.to_owned(), cur));
                    }
                    "qualified_identifier" => {
                        let name = cur.child_by_field_name("name")?;
                        match cur.child_by_field_name("scope") {
                            Some(scope) => {
                                work.push(Work::JoinQualified);
                                work.push(Work::Eval(scope));
                                work.push(Work::Eval(name));
                            }
                            None => {
                                work.push(Work::LeadingScope);
                                work.push(Work::Eval(name));
                            }
                        }
                    }
                    "field_expression" => {
                        let field = cur.child_by_field_name("field")?;
                        if field.kind() == "qualified_identifier" {
                            work.push(Work::Eval(field));
                        } else {
                            let receiver =
                                dereferenced(cur.child_by_field_name("argument")?, content);
                            work.push(Work::JoinField);
                            work.push(Work::Eval(receiver));
                            work.push(Work::Eval(field));
                        }
                    }
                    _ => return None,
                }
            }
            Work::LeadingScope => {
                let (name, token) = vals.pop()?;
                vals.push((format!("::{name}"), token));
            }
            Work::JoinQualified => {
                let (scope, _) = vals.pop()?;
                let (name, token) = vals.pop()?;
                vals.push((format!("{scope}::{name}"), token));
            }
            Work::JoinField => {
                let (receiver, _) = vals.pop()?;
                let (name, token) = vals.pop()?;
                vals.push((format!("{receiver}.{name}"), token));
            }
        }
    }
    vals.pop()
}

/// The object a member access reads: `(*p).x` reads `p`, as `p->x` does.
pub(in crate::signatures) fn dereferenced<'tree>(
    mut node: Node<'tree>,
    content: &str,
) -> Node<'tree> {
    loop {
        let inner = match node.kind() {
            "parenthesized_expression" => node.named_child(0),
            "pointer_expression"
                if node
                    .child_by_field_name("operator")
                    .is_some_and(|operator| node_text(operator, content) == Some("*")) =>
            {
                node.child_by_field_name("argument")
            }
            _ => None,
        };
        match inner {
            Some(inner) => node = inner,
            None => return node,
        }
    }
}
