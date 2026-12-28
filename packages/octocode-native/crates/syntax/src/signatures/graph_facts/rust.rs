//! Rust-specific graph-fact collectors: `use`-tree expansion, module
//! attributes/scopes, and unsupported-context detection.

use crate::signatures::node_kinds::kind_of;
use tree_sitter::Node;

use crate::signatures::nodes::node_text;

use super::{GraphAccumulator, NodePositions};
use octocode_engine::graph::GraphFactImport;
use octocode_engine::num::saturating_u32;

/// Outer attributes that precede one item, folded as `(path, unsupported)`
/// plus whether a `cfg` compiles the item only under test.
#[derive(Clone, Debug, Default)]
pub(super) struct RustAttributes {
    pub(super) path: Option<String>,
    /// The `path` a `cfg_attr` whose predicate requires test gives.
    pub(super) test_path: Option<String>,
    /// The `path` a `cfg_attr` whose predicate is false under test gives.
    pub(super) plain_path: Option<String>,
    pub(super) unsupported: bool,
    pub(super) cfg_test: bool,
    /// A bare `#[test]` on this item, independent of conditional compilation.
    pub(super) test_marker: bool,
    /// The start byte of the first attribute of the run that begins its
    /// line. The attributes belong to the item, so a test span starts there;
    /// one after other code on its line leaves that line to the code.
    pub(super) line_start: Option<usize>,
}

/// Context carried down the single graph-fact traversal, so no Rust collector
/// has to walk `Node::parent()` (a root-down search per call, O(n·depth)) or
/// `prev_named_sibling()` (a parent search plus a sibling scan).
#[derive(Clone, Debug, Default)]
pub(super) struct RustContext {
    /// Outer attributes directly preceding this node.
    pub(super) attributes: RustAttributes,
    /// Some strict ancestor is a `block`, `function_item` or `impl_item`.
    pub(super) block_local: bool,
    /// This node or an ancestor carries unsupported outer or inner attributes.
    pub(super) unsupported: bool,
    /// A strict ancestor compiles only under test (its span is recorded).
    pub(super) test: bool,
    /// Below a function body, not inside an item there
    /// ([`super::rust_bodies::body_below`]).
    pub(super) body: bool,
}

impl RustContext {
    /// Context for the children of `node`, whose own context is `self`.
    pub(super) fn for_children(&self, kind: &str) -> Self {
        Self {
            attributes: RustAttributes::default(),
            block_local: self.block_local
                || matches!(kind, "block" | "function_item" | "impl_item"),
            unsupported: self.unsupported,
            test: self.test,
            body: super::rust_bodies::body_below(self.body, kind),
        }
    }
}

/// Fold one more attribute into the run read so far, in source order: the
/// farthest (first written) `#[path]` wins, a repeated `#[path]` or any
/// non-lint attribute is unsupported. Each attribute is folded once as the
/// run grows, so a run of any length costs linear work.
fn fold_rust_attribute(folded: &mut RustAttributes, attribute: Node<'_>, content: &str) {
    #[cfg(test)]
    crate::signatures::tests::FOLDED_ATTRIBUTES.with(|count| count.set(count.get() + 1));
    // Read the marker once during the sibling pass. Walking back through
    // the comments above each function can cost quadratic time.
    if !folded.test_marker {
        let mut cursor = attribute.walk();
        folded.test_marker = attribute.named_children(&mut cursor).any(|inner| {
            kind_of(inner) == "attribute"
                && inner.named_child_count() == 1
                && inner.named_child(0).is_some_and(|name| {
                    kind_of(name) == "identifier" && node_text(name, content) == Some("test")
                })
        });
    }
    let inner = outer_attribute_body(attribute, content);
    let name = inner.split(['(', '=']).next().unwrap_or_default().trim();
    match name {
        "path" => {
            if let Some(value) = path_literal(inner) {
                if folded.path.is_some() {
                    folded.unsupported = true;
                } else {
                    folded.path = Some(value.to_owned());
                }
            } else {
                folded.unsupported = true;
            }
        }
        // `cfg` gates whether a module compiles, not which file it maps
        // to: the edge is conditional, not unknown.
        "cfg" => folded.cfg_test |= super::rust_cfg::cfg_requires_test(inner),
        "allow"
        | "warn"
        | "deny"
        | "forbid"
        | "expect"
        | "doc"
        | "deprecated"
        | "no_implicit_prelude"
        | "macro_use"
        | "test" => {}
        // A conditional attribute that rewrites the path does change it.
        "cfg_attr" if !inner.contains("path") => {}
        // Each arm names the file for one build: an arm that names none
        // for a build leaves the file another arm gave it.
        "cfg_attr" => {
            if let Some(path) =
                super::rust_cfg::cfg_attr_under_test(inner, "path").and_then(path_literal)
            {
                folded.test_path.get_or_insert_with(|| path.to_owned());
            }
            if let Some(path) =
                super::rust_cfg::cfg_attr_outside_test(inner, "path").and_then(path_literal)
            {
                folded.plain_path.get_or_insert_with(|| path.to_owned());
            }
            folded.unsupported = true;
        }
        _ => folded.unsupported = true,
    }
}

/// The text between `#[` and `]` of an outer attribute.
fn outer_attribute_body<'t>(attribute: Node<'_>, content: &'t str) -> &'t str {
    node_text(attribute, content)
        .unwrap_or_default()
        .trim()
        .strip_prefix("#[")
        .and_then(|text| text.strip_suffix(']'))
        .unwrap_or_default()
        .trim()
}

/// Where the test span of a node that holds its own outer attributes starts,
/// when one of them requires test. The grammar writes a struct literal's
/// `#[cfg(test)] name: value` inside one `field_initializer` (and a shorthand
/// `#[cfg(test)] name` inside a `shorthand_field_initializer`), so the
/// attribute gates that whole node, its value to its last line, not only the
/// name after it. The span starts as an item's does: at the first attribute
/// that begins its line, else at the line of the name.
pub(super) fn owned_test_start(kind: &str, children: &[Node<'_>], content: &str) -> Option<usize> {
    if !matches!(kind, "field_initializer" | "shorthand_field_initializer") {
        return None;
    }
    let mut cfg_test = false;
    let mut line_start = None;
    for child in children {
        match kind_of(child) {
            "attribute_item" => {
                if line_start.is_none() && begins_line(content, child.start_byte()) {
                    line_start = Some(child.start_byte());
                }
                cfg_test |=
                    super::rust_cfg::cfg_requires_test(outer_attribute_body(*child, content));
            }
            "line_comment" | "block_comment" => {}
            _ => return cfg_test.then(|| line_start.unwrap_or(child.start_byte())),
        }
    }
    None
}

/// The file a `path = "x.rs"` attribute body names, when it is a plain literal.
fn path_literal(attribute: &str) -> Option<&str> {
    attribute
        .split_once('=')?
        .1
        .trim()
        .strip_prefix('"')?
        .strip_suffix('"')
        .filter(|value| !value.contains('\\') && !value.contains('\0'))
}

/// Contexts for the named children of `node` (in order), computed in one
/// sibling pass: each child gets the attribute run directly before it
/// (comments are skipped, anything else ends the run), plus the inherited
/// ancestor flags (`inherited` is the parent's [`RustContext::for_children`]).
/// The caller adds the child's own inner attributes when it enters the child.
pub(super) fn rust_child_contexts(
    children: &[Node<'_>],
    content: &str,
    inherited: &RustContext,
) -> Vec<RustContext> {
    // The run's attributes folded so far; each attribute folds once.
    let mut run: Option<RustAttributes> = None;
    let mut contexts = Vec::with_capacity(children.len());
    for child in children {
        let attributes = run.clone().unwrap_or_default();
        contexts.push(RustContext {
            unsupported: inherited.unsupported || attributes.unsupported,
            block_local: inherited.block_local,
            test: inherited.test,
            body: inherited.body,
            attributes,
        });
        match kind_of(child) {
            "attribute_item" => {
                let folded = run.get_or_insert_with(RustAttributes::default);
                if folded.line_start.is_none() && begins_line(content, child.start_byte()) {
                    folded.line_start = Some(child.start_byte());
                }
                fold_rust_attribute(folded, *child, content);
            }
            "line_comment" | "block_comment" => {}
            // A tuple struct's field is `#[attr] pub Type` with no node of
            // its own: the attributes gate its type too, not only `pub`.
            "visibility_modifier" => {
                if let Some(attributes) = run.as_mut() {
                    attributes.test_marker = false;
                }
            }
            _ => run = None,
        }
    }
    contexts
}

/// Whether only whitespace precedes byte `at` on its line.
fn begins_line(content: &str, at: usize) -> bool {
    let before = content.get(..at).unwrap_or_default();
    before
        .rsplit_once('\n')
        .map_or(before, |(_, line)| line)
        .trim()
        .is_empty()
}

pub(super) fn rust_inner_unsupported(node: Node<'_>, content: &str) -> bool {
    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    rust_inner_unsupported_among(&children, content)
}

/// [`rust_inner_unsupported`] over a node's already-read named children.
pub(super) fn rust_inner_unsupported_among(children: &[Node<'_>], content: &str) -> bool {
    children.iter().any(|&child| {
        if kind_of(child) != "inner_attribute_item" {
            return false;
        }
        let text = node_text(child, content).unwrap_or_default();
        let inner = text
            .trim()
            .strip_prefix("#![")
            .and_then(|text| text.strip_suffix(']'))
            .unwrap_or_default()
            .trim();
        let name = inner.split(['(', '=']).next().unwrap_or_default().trim();
        !(matches!(
            name,
            "allow"
                | "warn"
                | "deny"
                | "forbid"
                | "expect"
                | "doc"
                | "deprecated"
                | "no_implicit_prelude"
                | "cfg"
                | "macro_use"
        ) || name == "cfg_attr" && !inner.contains("path"))
    })
}

/// Expand Rust use trees through grammar nodes, preserving aliases and multiline groups.
pub(super) fn collect_rust_imports(
    node: Node<'_>,
    module_scope: &[String],
    content: &str,
    index: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
    unsupported: bool,
    deadline: std::time::Instant,
) {
    let mut pending = vec![(node, String::new())];
    while let Some((node, prefix)) = pending.pop() {
        if std::time::Instant::now() >= deadline {
            return;
        }
        let text = node_text(node, content).unwrap_or_default();
        match kind_of(node) {
            "use_list" => {
                let mut cursor = node.walk();
                let children_start = pending.len();
                for child in node.named_children(&mut cursor) {
                    pending.push((child, prefix.clone()));
                }
                pending[children_start..].reverse();
            }
            "scoped_use_list" => {
                let path = node
                    .child_by_field_name("path")
                    .and_then(|n| node_text(n, content))
                    .unwrap_or_default();
                let joined = if prefix.is_empty() {
                    path.to_owned()
                } else {
                    format!("{prefix}::{path}")
                };
                if let Some(list) = node.child_by_field_name("list") {
                    pending.push((list, joined));
                }
            }
            _ => {
                let (path_node, alias_node) = if kind_of(node) == "use_as_clause" {
                    (
                        node.child_by_field_name("path").unwrap_or(node),
                        node.child_by_field_name("alias"),
                    )
                } else {
                    (node, None)
                };
                let path = node_text(path_node, content).unwrap_or(text);
                let alias = alias_node.and_then(|alias| node_text(alias, content));
                let imported_node = path_node.child_by_field_name("name").unwrap_or(path_node);
                let imported_node =
                    matches!(kind_of(imported_node), "identifier" | "type_identifier")
                        .then_some(imported_node);
                let specifier = if path == "self" && !prefix.is_empty() {
                    prefix.to_owned()
                } else if prefix.is_empty() {
                    path.to_owned()
                } else {
                    format!("{prefix}::{path}")
                };
                let imported = specifier
                    .rsplit("::")
                    .next()
                    .unwrap_or(&specifier)
                    .to_owned();
                let line = index.range(node).start.line + 1;
                acc.imports.push(GraphFactImport {
                    id: format!("import:{specifier}:{line}:{}", acc.imports.len()),
                    specifier,
                    line,
                    import_kind: "value".to_owned(),
                    local_name: Some(alias.unwrap_or(&imported).to_owned()),
                    imported_name: Some(imported),
                    imported_range: imported_node.map(|name| index.range(name)),
                    local_range: alias_node.or(imported_node).map(|name| index.range(name)),
                    resolution_hint: unsupported.then(|| "unsupported".to_owned()),
                    module_scope: Some(module_scope.to_vec()),
                    scope_id: None,
                    type_use_only: false,
                });
            }
        }
    }
}

/// The Rust qualified paths `node` holds outside call and `use` position,
/// recorded so the linker can depend on their module prefix: an outermost
/// `scoped_identifier`/`scoped_type_identifier` (a constant, type, variant,
/// or function used as a value), or a `a::b` token run inside a macro token
/// tree, which the grammar leaves as flat tokens. Call callees and macro
/// names are call facts already; `use` items are imports. `ancestors` are
/// the node's ancestors, root first.
pub(super) fn collect_rust_paths(
    node: Node<'_>,
    ancestors: &[Node<'_>],
    content: &str,
    index: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
    caller_id: Option<&str>,
    inline_depth: usize,
) {
    let mut record = |path: String, line: u32| {
        if path.contains("::") && !path.starts_with("Self::") && !path.starts_with('<') {
            acc.paths.push(octocode_engine::graph::GraphFactPath {
                line,
                path,
                caller_id: caller_id.map(str::to_owned),
                inline_depth: saturating_u32(inline_depth),
            });
        }
    };
    match kind_of(node) {
        "scoped_identifier" | "scoped_type_identifier" => {
            let parent = ancestors.last();
            let prefix_or_callee = parent.is_some_and(|parent| {
                matches!(
                    kind_of(parent),
                    "scoped_identifier" | "scoped_type_identifier"
                ) || ["function", "macro"]
                    .iter()
                    .any(|field| parent.child_by_field_name(field) == Some(node))
            });
            // A `use` names what it imports itself, and the path of a
            // restricted visibility (`pub(in crate::local_search)`) names
            // the module an item is visible in: neither references it.
            if prefix_or_callee
                || ancestors.iter().any(|ancestor| {
                    matches!(kind_of(ancestor), "use_declaration" | "visibility_modifier")
                })
            {
                return;
            }
            if let Some(text) = node_text(node, content) {
                record(
                    text.split_whitespace().collect(),
                    index.range(node).start.line + 1,
                );
            }
        }
        "token_tree" => {
            // (path so far, its line, the last token was `::`)
            let mut run: Option<(String, u32, bool)> = None;
            let mut cursor = node.walk();
            for token in node.children(&mut cursor) {
                let kind = kind_of(token);
                let name = matches!(kind, "identifier" | "crate" | "self" | "super");
                match (&mut run, kind, name) {
                    (Some((_, _, separated @ false)), "::", _) => *separated = true,
                    (Some((path, _, separated @ true)), _, true) => {
                        path.push_str("::");
                        path.push_str(node_text(token, content).unwrap_or_default());
                        *separated = false;
                    }
                    _ => {
                        if let Some((path, line, _)) = run.take() {
                            record(path, line);
                        }
                        if name {
                            run = Some((
                                node_text(token, content).unwrap_or_default().to_owned(),
                                index.range(token).start.line + 1,
                                false,
                            ));
                        }
                    }
                }
            }
            if let Some((path, line, _)) = run {
                record(path, line);
            }
        }
        _ => {}
    }
}

/// Records a bare Rust type name `node` writes in type or struct-literal
/// position (`&Saved`, `Option<Saved>`, `Saved { .. }`, `impl Saved`), at
/// its first line. A qualified type, a declaration's own name, a generic
/// parameter's declaration, an associated-type binding's name, `Self` and a
/// `use` item's names are no such use.
pub(super) fn collect_rust_type_name(
    node: Node<'_>,
    ancestors: &[Node<'_>],
    content: &str,
    index: &NodePositions<'_>,
    acc: &mut GraphAccumulator,
) {
    if kind_of(node) != "type_identifier" {
        return;
    }
    let Some(parent) = ancestors.last() else {
        return;
    };
    let declares = match kind_of(parent) {
        "scoped_type_identifier" => true,
        "struct_item" | "enum_item" | "union_item" | "trait_item" | "type_item"
        | "associated_type" | "type_parameter" | "type_binding" => {
            parent.child_by_field_name("name") == Some(node)
        }
        _ => false,
    };
    if declares
        || ancestors
            .iter()
            .any(|ancestor| kind_of(ancestor) == "use_declaration")
    {
        return;
    }
    let Some(name) = node_text(node, content).filter(|name| *name != "Self") else {
        return;
    };
    acc.type_names
        .entry(name.to_owned())
        .or_insert(index.range(node).start.line + 1);
}
