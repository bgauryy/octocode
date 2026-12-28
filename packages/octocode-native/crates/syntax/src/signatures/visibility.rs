//! Visibility hints from a declaration's own header, selected by its grammar.

use crate::signatures::node_kinds::kind_of;
use tree_sitter::Node;

use super::nodes::node_text;

#[derive(Clone, Copy)]
pub(crate) enum VisibilityAdapter {
    TopLevel,
    Module,
    /// JS/TS read by the tree-sitter lane: `export` is written in the source.
    EsModule,
    Rust,
    Go,
    CFamily,
    Java,
    #[cfg(feature = "tree-sitter-asm")]
    None,
    #[cfg(feature = "tree-sitter-scala")]
    Scala,
    #[cfg(feature = "tree-sitter-c-sharp")]
    CSharp,
}

impl VisibilityAdapter {
    pub(super) fn transparent_namespace(self, node: Node<'_>) -> bool {
        matches!(self, Self::CFamily)
            && kind_of(node) == "namespace_definition"
            && node.child_by_field_name("name").is_some()
    }

    pub(super) fn exported(
        self,
        node: Node<'_>,
        ancestors: &[Node<'_>],
        content: &str,
        name: &str,
        parent: Option<&str>,
        public_namespace_scope: bool,
    ) -> bool {
        match self {
            Self::Module => {
                parent.is_none()
                    && !header_has(
                        node,
                        content,
                        &["modifiers"],
                        &["private", "protected", "internal"],
                    )
            }
            Self::TopLevel => parent.is_none() && !name.starts_with('_'),
            Self::EsModule => parent.is_none() && is_written_export(ancestors),
            Self::Rust => {
                let explicit_pub = node_text(node, content)
                    .unwrap_or("")
                    .trim_start()
                    .strip_prefix("pub")
                    .is_some_and(|rest| rest.starts_with(char::is_whitespace));
                // Variants of an enum and items declared inside a trait inherit
                // their enclosing item's visibility (`hidden_by_owner` filters
                // private enums/traits).
                let implicit_pub = kind_of(node) == "enum_variant"
                    || ancestors
                        .iter()
                        .rev()
                        .find(|a| !matches!(kind_of(*a), "declaration_list" | "enum_variant_list"))
                        .is_some_and(|owner| matches!(kind_of(owner), "trait_item" | "enum_item"));
                explicit_pub || implicit_pub
            }
            Self::Go => name.chars().next().is_some_and(char::is_uppercase),
            Self::CFamily => {
                (parent.is_none() || public_namespace_scope)
                    && !(kind_of(node) == "namespace_definition"
                        && node.child_by_field_name("name").is_none())
                    && !header_has(node, content, &["storage_class_specifier"], &["static"])
            }
            Self::Java => {
                let explicit_public = header_has(node, content, &["modifiers"], &["public"]);
                let non_public =
                    header_has(node, content, &["modifiers"], &["private", "protected"]);
                let implicit_public = kind_of(node) == "enum_constant"
                    || ancestors
                        .last()
                        .is_some_and(|owner| kind_of(*owner) == "interface_body");
                (explicit_public || implicit_public) && !non_public
            }
            #[cfg(feature = "tree-sitter-c-sharp")]
            Self::CSharp => {
                let explicit_public = header_has(node, content, &["modifier"], &["public"]);
                let non_public = header_has(
                    node,
                    content,
                    &["modifier"],
                    &["private", "protected", "internal"],
                );
                let implicit_public = kind_of(node) == "enum_member_declaration"
                    || ancestors
                        .iter()
                        .rev()
                        .find(|a| kind_of(*a) != "declaration_list")
                        .is_some_and(|owner| kind_of(owner) == "interface_declaration");
                (explicit_public || implicit_public) && !non_public
            }
            #[cfg(feature = "tree-sitter-scala")]
            Self::Scala => {
                (parent.is_none() || parent.is_some_and(is_type_id))
                    && !name.starts_with('_')
                    && !header_has(
                        node,
                        content,
                        &["modifiers", "access_modifier"],
                        &["private", "protected"],
                    )
            }
            #[cfg(feature = "tree-sitter-asm")]
            Self::None => false,
        }
    }
}

/// Whether a declaration id (`declaration:…@byte:kind`) names a type, whose
/// members a Scala caller reaches through it.
#[cfg(feature = "tree-sitter-scala")]
fn is_type_id(id: &str) -> bool {
    id.rsplit_once(':').is_some_and(|(_, kind)| {
        matches!(
            kind,
            "class" | "trait" | "module" | "interface" | "enum" | "struct"
        )
    })
}

/// Whether the declaration under `ancestors` sits in an `export` statement,
/// directly or through the variable statement or `declare` that wraps it.
fn is_written_export(ancestors: &[Node<'_>]) -> bool {
    ancestors
        .iter()
        .rev()
        .find(|parent| {
            !matches!(
                kind_of(*parent),
                "lexical_declaration" | "variable_declaration" | "ambient_declaration"
            )
        })
        .is_some_and(|parent| kind_of(parent) == "export_statement")
}

fn header_has(node: Node<'_>, content: &str, containers: &[&str], keywords: &[&str]) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).any(|child| {
        if containers.contains(&kind_of(child)) {
            modifier_has(child, content, keywords, 0)
        } else if kind_of(node) == "template_declaration"
            && kind_of(child) != "template_parameter_list"
        {
            header_has(child, content, containers, keywords)
        } else {
            false
        }
    })
}

fn modifier_has(node: Node<'_>, content: &str, keywords: &[&str], depth: u8) -> bool {
    if keywords.contains(&kind_of(node))
        || node_text(node, content).is_some_and(|text| keywords.contains(&text))
    {
        return true;
    }
    if depth >= 2 {
        return false;
    }
    let mut cursor = node.walk();
    node.children(&mut cursor).any(|child| {
        keywords.contains(&kind_of(child))
            || (kind_of(child) == "access_modifier"
                && modifier_has(child, content, keywords, depth + 1))
    })
}
