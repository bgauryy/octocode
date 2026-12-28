//! Static script loads and qualified Kotlin names. Inspect syntax only. A
//! computed file path or command has no literal dependency to resolve.

use super::{GraphAccumulator, GraphFactImport, NodePositions};
use crate::signatures::node_kinds::kind_of;
use crate::signatures::nodes::{compact_identifier, node_text};
use tree_sitter::Node;

fn literal_load<'a>(node: Node<'_>, content: &'a str, ext: &str) -> Option<&'a str> {
    let literal = match (ext, kind_of(node)) {
        ("sh", "command") => {
            let name = node.child_by_field_name("name")?;
            if !matches!(node_text(name, content)?, "source" | ".") {
                return None;
            }
            node.child_by_field_name("argument")?
        }
        ("ps1", "command") => {
            let op = node.named_child(0)?;
            if kind_of(op) != "command_invokation_operator" || node_text(op, content)? != "." {
                return None;
            }
            node.child_by_field_name("command_name")?.named_child(0)?
        }
        (
            "php",
            "require_expression"
            | "require_once_expression"
            | "include_expression"
            | "include_once_expression",
        ) => {
            let expr = node.named_child(0)?;
            if kind_of(expr) == "parenthesized_expression" {
                expr.named_child(0)?
            } else {
                expr
            }
        }
        _ => return None,
    };
    let raw = node_text(literal, content)?;
    let specifier = match kind_of(literal) {
        "word" | "command_name" | "path_command_name" => raw,
        "string" | "raw_string" | "encapsed_string" | "string_literal" => {
            let quote = raw.chars().next().filter(|q| matches!(q, '\'' | '"'))?;
            raw.strip_prefix(quote)?.strip_suffix(quote)?
        }
        _ => return None,
    };
    if specifier.is_empty()
        || specifier.contains(['$', '`', '*', '?', '[', ']', '\n', '\r', '"', '\''])
        || (ext != "ps1" && specifier.contains('\\'))
    {
        return None;
    }
    Some(specifier)
}

pub(super) fn collect(
    node: Node<'_>,
    content: &str,
    positions: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
    scope: Option<&str>,
) {
    if node.has_error() {
        return;
    }
    if acc.ext == "kt" && kind_of(node) == "import" {
        kotlin_import(node, content, positions, acc);
    } else if scope.is_none()
        && let Some(specifier) = literal_load(node, content, &acc.ext)
    {
        let line = positions.range(node).start.line + 1;
        acc.imports.push(GraphFactImport {
            id: format!("import:{line}:{}", acc.imports.len()),
            specifier: specifier.to_owned(),
            line,
            import_kind: "value".to_owned(),
            imported_name: Some("*".to_owned()),
            ..GraphFactImport::default()
        });
    }
}

fn kotlin_import(
    node: Node<'_>,
    content: &str,
    positions: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
) {
    let mut cursor = node.walk();
    if node
        .children(&mut cursor)
        .any(|child| kind_of(child) == "*")
    {
        return;
    }
    let Some(path) = node
        .named_children(&mut cursor)
        .find(|child| kind_of(*child) == "qualified_identifier")
    else {
        return;
    };
    let Some(name) = path
        .named_children(&mut cursor)
        .filter(|n| kind_of(*n) == "identifier")
        .last()
    else {
        return;
    };
    let alias = node
        .named_children(&mut cursor)
        .find(|child| kind_of(*child) == "identifier")
        .unwrap_or(name);
    let Some(specifier) = node_text(path, content) else {
        return;
    };
    let line = positions.range(node).start.line + 1;
    acc.imports.push(GraphFactImport {
        id: format!("import:{line}:{}", acc.imports.len()),
        specifier: specifier.to_owned(),
        line,
        import_kind: "value".to_owned(),
        imported_name: node_text(name, content).and_then(compact_identifier),
        local_name: node_text(alias, content).and_then(compact_identifier),
        imported_range: Some(positions.range(name)),
        local_range: Some(positions.range(alias)),
        ..GraphFactImport::default()
    });
}

pub(super) fn qualify_kotlin_exports(root: Node<'_>, content: &str, acc: &mut GraphAccumulator) {
    if acc.ext != "kt" {
        return;
    }
    let mut cursor = root.walk();
    let Some(package) = root
        .named_children(&mut cursor)
        .find(|n| kind_of(*n) == "package_header" && !n.has_error())
        .and_then(|header| header.named_child(0))
        .filter(|name| kind_of(*name) == "qualified_identifier")
        .and_then(|name| node_text(name, content))
    else {
        return;
    };
    for decl in &mut acc.declarations {
        if decl.exported && decl.kind == "function" && decl.parent.is_none() {
            decl.exported_as.push(format!("{package}.{}", decl.name));
        }
    }
}
