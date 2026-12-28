//! Which nodes declare what: declaration kinds, the name and extent of a
//! declaration, C-family declarators, and export visibility.

use crate::signatures::node_kinds::kind_of;
use tree_sitter::Node;

use super::{name_node, node_text};

pub(super) fn declaration_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "function_item"
        | "function_signature_item"
        | "method_elem"
        | "function_definition"
        | "function_declaration"
        | "method_declaration"
        | "method_definition"
        | "local_function_statement" => Some("function"),
        "constructor_declaration" | "compact_constructor_declaration" => Some("constructor"),
        "class_definition"
        | "class_declaration"
        | "abstract_class_declaration"
        | "class_specifier" => Some("class"),
        "struct_item" | "struct_specifier" | "struct_declaration" | "union_item"
        | "union_specifier" => Some("struct"),
        "enum_item" | "enum_declaration" | "enum_specifier" | "enum_definition" => Some("enum"),
        "trait_item" => Some("trait"),
        "interface_declaration" | "annotation_type_declaration" | "concept_definition" => {
            Some("interface")
        }
        "impl_item" => Some("impl"),
        "mod_item" | "module_declaration" => Some("module"),
        // C#: namespaces, records, properties, delegates. TypeScript
        // `namespace N {}` is an `internal_module`.
        "namespace_declaration"
        | "namespace_definition"
        | "file_scoped_namespace_declaration"
        | "internal_module" => Some("namespace"),
        "record_declaration" => Some("class"),
        "property_declaration" => Some("property"),
        "delegate_declaration" => Some("type"),
        "const_item" | "const_declaration" | "static_item" => Some("constant"),
        // Rust variants, Java constants, C# members, C/C++ enumerators, Scala
        // 3 cases and TypeScript `A = 1` members.
        "enum_variant"
        | "enum_constant"
        | "enum_member_declaration"
        | "enumerator"
        | "simple_enum_case"
        | "full_enum_case"
        | "enum_assignment" => Some("enumMember"),
        "type_item"
        | "type_declaration"
        | "type_alias"
        | "type_alias_declaration"
        | "type_alias_statement"
        | "alias_declaration"
        | "type_definition"
        | "type_spec" => Some("type"),
        "macro_definition" => Some("macro"),
        // Generic Assembly grammars model navigation anchors as labels rather
        // than high-level function declarations; a Rust label names a loop or
        // block (only where it is defined: `declaration_given`).
        "label" => Some("label"),
        _ => None,
    }
}

/// Whether a C# `record_declaration` is a `record struct` (in
/// `tree-sitter-c-sharp` 0.23 both `record` and `record struct` parse as
/// `record_declaration`, distinguished by an anonymous `"struct"` child).
pub(in crate::signatures) fn is_csharp_record_struct(node: Node<'_>) -> bool {
    if kind_of(node) != "record_declaration" {
        return false;
    }
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|child| !child.is_named() && kind_of(child) == "struct")
}

/// The declaration `node` introduces, as its kind and the node holding its
/// name. Extends [`declaration_kind`] with shapes whose kind depends on
/// context or whose name is not the first name-like child: Scala objects,
/// traits, `val`s and `var`s, C/C++ macros and file-scope constants, each
/// data member a field declares ([`member_field`]), and Python module-level
/// and class-level assignments.
pub(in crate::signatures) fn declaration<'t>(
    node: Node<'t>,
    content: &str,
) -> Option<(&'static str, Node<'t>)> {
    declaration_given(node, || parents_of(node, &[]), content)
}

/// [`declaration`] for a walk that knows `node`'s `ancestors` (root first,
/// nearest last): `Node::parent()` searches from the root, so it climbs only
/// past the outermost one it knows.
pub(in crate::signatures) fn declaration_in<'t>(
    node: Node<'t>,
    ancestors: &[Node<'t>],
    content: &str,
) -> Option<(&'static str, Node<'t>)> {
    declaration_given(node, || parents_of(node, ancestors), content)
}

/// `node`'s parents, nearest first: the `known` ones (root first, nearest
/// last, as a walk keeps its path), then the ones climbed from the outermost
/// of those, each only when it is asked for.
fn parents_of<'t, 'a>(
    node: Node<'t>,
    known: &'a [Node<'t>],
) -> impl Iterator<Item = Node<'t>> + Clone + 'a {
    let top = known.first().copied().unwrap_or(node);
    known
        .iter()
        .rev()
        .copied()
        .chain(std::iter::successors(Some(top), Node::parent).skip(1))
}

/// The field declaration a data member `node` belongs to, given `node`'s
/// parents nearest first: a declarator of a Java or C/C++ field or a Java
/// interface constant (`declarator`, one per name of `int a, b;`), a name of
/// a Go or Rust field (`name`), or a C# field or event field's
/// `variable_declarator`. A function declarator declares a member function,
/// not data.
pub(in crate::signatures) fn member_field<'t>(
    node: Node<'t>,
    mut parents: impl Iterator<Item = Node<'t>>,
) -> Option<Node<'t>> {
    // Only a declarator or a name is one; other nodes ask for no parent.
    if !(is_declarator_leaf(kind_of(node)) || kind_of(node).ends_with("_declarator")) {
        return None;
    }
    let parent = parents.next()?;
    match kind_of(parent) {
        // A field that holds a parse error is recovery, not a member: a
        // macro line with no semicolon (Qt's `Q_OBJECT`) reads as a field
        // named by the next word.
        "field_declaration" | "constant_declaration" if parent.has_error() => None,
        "field_declaration" | "constant_declaration" => {
            let in_field = |field: &str| {
                let mut cursor = parent.walk();
                parent
                    .children_by_field_name(field, &mut cursor)
                    .any(|child| child.id() == node.id())
            };
            ((in_field("declarator") && !is_function_declarator(node)) || in_field("name"))
                .then_some(parent)
        }
        "variable_declaration" if kind_of(node) == "variable_declarator" => {
            parents.next().filter(|field| {
                matches!(
                    kind_of(field),
                    "field_declaration" | "event_field_declaration"
                )
            })
        }
        _ => None,
    }
}

/// Languages that write a function type for a data member
/// ([`function_typed`]).
#[derive(Clone, Copy)]
pub(in crate::signatures) enum FunctionTypes {
    #[cfg(feature = "tree-sitter-scala")]
    Scala,
    #[cfg(feature = "tree-sitter-c-sharp")]
    CSharp,
    CFamily,
}

/// Whether the data member `node`, declared by `written` (its field
/// declaration, or `node` itself), holds a function by its declared type, so
/// a call of the member invokes it: a Scala function type (`A => B`,
/// `FunctionN[..]`, `PartialFunction[..]`) or an untyped `val` holding a
/// lambda; a C# `Action` or `Func` field or property; a C++ `std::function`
/// or a function-pointer declarator. Only the written type counts: a type the
/// repository declares (a C# delegate, a Scala alias) is not resolved here.
pub(in crate::signatures) fn function_typed(
    language: FunctionTypes,
    node: Node<'_>,
    written: Node<'_>,
    content: &str,
) -> bool {
    // `int (*fp)(int);`: a field's function declarator declares a pointer
    // (a member function is no data member).
    if matches!(language, FunctionTypes::CFamily) && kind_of(node) == "function_declarator" {
        return true;
    }
    let ty = written.child_by_field_name("type").or_else(|| {
        // A C# field holds its type on its `variable_declaration`.
        let mut cursor = written.walk();
        written
            .named_children(&mut cursor)
            .find(|child| kind_of(child) == "variable_declaration")?
            .child_by_field_name("type")
    });
    let Some(ty) = ty else {
        #[cfg(feature = "tree-sitter-scala")]
        if matches!(language, FunctionTypes::Scala) {
            return written
                .child_by_field_name("value")
                .is_some_and(|value| kind_of(value) == "lambda_expression");
        }
        return false;
    };
    let Some(text) = node_text(ty, content) else {
        return false;
    };
    let head = text.split(['<', '[']).next().unwrap_or(text).trim();
    let (scope, name) = head
        .rsplit_once("::")
        .or_else(|| head.rsplit_once('.'))
        .unwrap_or(("", head));
    match language {
        #[cfg(feature = "tree-sitter-scala")]
        FunctionTypes::Scala => {
            kind_of(ty) == "function_type"
                || name == "PartialFunction"
                || name.strip_prefix("Function").is_some_and(|arity| {
                    !arity.is_empty() && arity.bytes().all(|b| b.is_ascii_digit())
                })
        }
        #[cfg(feature = "tree-sitter-c-sharp")]
        FunctionTypes::CSharp => matches!(name, "Action" | "Func"),
        FunctionTypes::CFamily => name == "function" && scope.trim_start_matches("::") == "std",
    }
}

/// Whether a declaration under `parent` sits at file or namespace scope: a
/// preprocessor block (an include guard, `#ifdef __cplusplus`), a C++
/// `template_declaration`, or a braceless `extern "C"` `linkage_specification`
/// opens no scope.
fn at_file_scope(mut parent: Option<Node<'_>>) -> bool {
    while let Some(block) = parent.filter(|block| {
        matches!(
            kind_of(block),
            "preproc_ifdef"
                | "preproc_if"
                | "preproc_else"
                | "preproc_elif"
                | "preproc_elifdef"
                | "template_declaration"
                | "linkage_specification"
        )
    }) {
        parent = block.parent();
    }
    parent.is_some_and(|parent| matches!(kind_of(parent), "translation_unit" | "declaration_list"))
}

fn declaration_given<'t, P: Iterator<Item = Node<'t>> + Clone>(
    node: Node<'t>,
    parents: impl Fn() -> P,
    content: &str,
) -> Option<(&'static str, Node<'t>)> {
    let parent = || parents().next();
    let node_kind = kind_of(node);
    // Shell functions have grammar-specific name tokens. Select the
    // declaration directly so a parameter or command in the body cannot win.
    if node_kind == "function_statement" {
        return node
            .named_child(0)
            .filter(|name| kind_of(*name) == "function_name")
            .map(|name| ("function", name));
    }
    if node_kind == "function_definition"
        && let Some(name) = node.child_by_field_name("name")
        && kind_of(name) == "word"
    {
        return Some(("function", name));
    }
    if let Some(field) = member_field(node, parents()) {
        let name = if is_declarator_leaf(kind_of(node)) {
            Some(node)
        } else {
            declarator_name(node)
        }?;
        let constant =
            kind_of(field) == "constant_declaration" || is_constant_field(field, content);
        return Some((if constant { "constant" } else { "property" }, name));
    }
    // A namespace keeps its whole qualified name. An unnamed C-family
    // namespace selects its keyword; its display label is structural, not a binder.
    if matches!(
        node_kind,
        "namespace_declaration" | "file_scoped_namespace_declaration" | "namespace_definition"
    ) {
        return node
            .child_by_field_name("name")
            .or_else(|| {
                if node_kind != "namespace_definition" {
                    return None;
                }
                let mut cursor = node.walk();
                node.children(&mut cursor)
                    .find(|child| kind_of(child) == "namespace" && !child.is_missing())
            })
            .map(|name| ("namespace", name));
    }
    // A Go `type` or `const` declaration only wraps its specs (`type X …`, a
    // grouped `type ( … )`, `const ( … )`); each spec is the declaration.
    if matches!(node_kind, "type_declaration" | "const_declaration") {
        let mut cursor = node.walk();
        if node
            .named_children(&mut cursor)
            .any(|child| matches!(kind_of(child), "type_spec" | "type_alias" | "const_spec"))
        {
            return None;
        }
    }
    // C/C++ name an enum constant `enumerator`, and tree-sitter-scala a
    // for-comprehension generator (`x <- xs`): only one in an enum's
    // `enumerator_list` (through preprocessor blocks) declares a member.
    if node_kind == "enumerator"
        && parents()
            .find(|parent| !kind_of(parent).starts_with("preproc_"))
            .is_none_or(|parent| kind_of(parent) != "enumerator_list")
    {
        return None;
    }
    if matches!(
        node_kind,
        "struct_specifier" | "union_specifier" | "enum_specifier" | "class_specifier"
    ) {
        // Anonymous aggregates have no tag binding. Descending to a member's
        // name would invent a type declaration with that member's name.
        let kind = declaration_kind(node_kind)?;
        return node.child_by_field_name("name").map(|name| (kind, name));
    }
    // A Go type names what it declares, as gopls and lspSearch do: a
    // struct, an interface, else a type (an alias, a defined type).
    if node_kind == "type_spec" {
        let kind = match node.child_by_field_name("type").map(kind_of) {
            Some("struct_type") => "struct",
            Some("interface_type") => "interface",
            _ => "type",
        };
        return node.child_by_field_name("name").map(|name| (kind, name));
    }
    // A Rust label is declared where `'name:` opens a loop or block; the
    // `'name` of a `break` or `continue` only uses it.
    if node_kind == "label"
        && parent().is_some_and(|parent| {
            matches!(kind_of(parent), "break_expression" | "continue_expression")
        })
    {
        return None;
    }
    // C# `record struct` parses as `record_declaration` with an anonymous
    // `struct` token; emit `kind: "struct"` rather than `"class"`.
    if node_kind == "record_declaration" && is_csharp_record_struct(node) {
        return name_node(node).map(|name| ("struct", name));
    }
    // Python PEP 695 `type Foo[T] = ...` puts the alias name under `left`.
    if node_kind == "type_alias_statement"
        && let Some(left) = node.child_by_field_name("left")
    {
        return name_node(left).map(|name| ("type", name));
    }
    if let Some(kind) = declaration_kind(node_kind) {
        // C/C++ definitions carry no `name` field: the name sits in the
        // declarator chain, and the `type` field (a named return type such as
        // `Tensor`, or an attribute macro such as `__init`) must not be taken.
        if node.child_by_field_name("name").is_none()
            && node.child_by_field_name("declarator").is_some()
            && let Some(name) = declarator_name(node)
        {
            return Some((kind, name));
        }
        return name_node(node).map(|name| (kind, name));
    }
    match node_kind {
        "object_definition" => node
            .child_by_field_name("name")
            .map(|name| ("module", name)),
        "trait_definition" => node.child_by_field_name("name").map(|name| ("trait", name)),
        // A Scala `given` is a term; an anonymous one has only the type it
        // provides to name it.
        "given_definition" => node
            .child_by_field_name("name")
            .or_else(|| node.child_by_field_name("return_type"))
            .map(|name| ("constant", name)),
        // A member or top-level `val` or `var`; a local one is a value of its
        // block, as a local of any other grammar is.
        "val_definition" | "var_definition"
            if !parent()
                .is_some_and(|parent| matches!(kind_of(parent), "block" | "indented_block")) =>
        {
            let kind = if node_kind == "val_definition" {
                "constant"
            } else {
                "variable"
            };
            node.child_by_field_name("pattern")
                .filter(|pattern| kind_of(pattern) == "identifier")
                .map(|name| (kind, name))
        }
        "preproc_def" | "preproc_function_def" => {
            node.child_by_field_name("name").map(|name| ("macro", name))
        }
        // A Python attribute a method assigns through its receiver.
        "attribute" => instance_attribute(node, parents(), content)
            .and_then(|_| node.child_by_field_name("attribute"))
            .map(|name| ("property", name)),
        // A TypeScript enum member written without a value is its name alone.
        "property_identifier" if parent().is_some_and(|parent| kind_of(parent) == "enum_body") => {
            Some(("enumMember", node))
        }
        // A Go embedded field: a field declaration of a type alone, named
        // by that type.
        "field_declaration"
            if node.child_by_field_name("name").is_none()
                && node.child_by_field_name("declarator").is_none() =>
        {
            node.child_by_field_name("type")
                .and_then(embedded_type_name)
                .map(|name| ("property", name))
        }
        // C++ member function declarations (`void go();`, a pure virtual).
        "field_declaration" if is_function_prototype(node) => {
            declarator_name(node).map(|name| ("function", name))
        }
        // C/C++ prototypes (`void f(void);`, a header's API) and
        // `const`/`constexpr` variables at file or namespace scope.
        "declaration" if at_file_scope(parent()) && is_function_prototype(node) => {
            declarator_name(node).map(|name| ("function", name))
        }
        "declaration" if at_file_scope(parent()) && has_const_qualifier(node, content) => {
            declarator_name(node).map(|name| ("constant", name))
        }
        // Python `NAME = value` (or `name: T`) at module level, a variable,
        // or in a class body, a class attribute.
        "expression_statement" => {
            // Reject non-assignment statements before resolving the parent:
            // tree-sitter finds a node's parent by searching from the root.
            let assignment = node
                .named_child(0)
                .filter(|child| kind_of(child) == "assignment")?;
            let left = assignment
                .child_by_field_name("left")
                .filter(|left| kind_of(left) == "identifier")?;
            let mut parents = parents();
            let unwritten = match kind_of(parents.next()?) {
                "module" => "variable",
                "block" if kind_of(parents.next()?) == "class_definition" => "property",
                _ => return None,
            };
            let name = node_text(left, content)?;
            let constant =
                name.chars().any(char::is_alphabetic) && !name.chars().any(char::is_lowercase);
            Some((if constant { "constant" } else { unwritten }, left))
        }
        _ => None,
    }
}

/// The name of the type a Go embedded field embeds: `Reader` of
/// `io.Reader`, `Base` of `*Base`, `List` of `List[int]`.
fn embedded_type_name(ty: Node<'_>) -> Option<Node<'_>> {
    match kind_of(ty) {
        "type_identifier" => Some(ty),
        "qualified_type" => ty.child_by_field_name("name"),
        "pointer_type" => ty.named_child(0).and_then(embedded_type_name),
        "generic_type" => ty.child_by_field_name("type").and_then(embedded_type_name),
        _ => None,
    }
}

/// Where a Python instance attribute is declared: the method and class of
/// an attribute `node` that is an assignment target through the method's
/// receiver (its first parameter, whatever its name), given `node`'s
/// parents nearest first.
pub(in crate::signatures) struct InstanceAttribute<'t> {
    pub(in crate::signatures) class: Node<'t>,
    /// The method is `__init__`, whose attributes come first.
    pub(in crate::signatures) in_init: bool,
}

/// The [`InstanceAttribute`] an attribute `node` declares: `self.x = …`,
/// `self.x: T = …`, each target of `self.a, self.b = …` and of a chained
/// `self.c = self.d = …`, at any depth of the method's own blocks, in a
/// method of a class that is not a `@staticmethod`. A source (`… = self.x`),
/// another object's attribute, a nested attribute (`self.a.b`) and a nested
/// function's or class's assignment declare nothing. The caller keeps one
/// declaration per class and name.
pub(in crate::signatures) fn instance_attribute<'t>(
    node: Node<'t>,
    mut parents: impl Iterator<Item = Node<'t>>,
    content: &str,
) -> Option<InstanceAttribute<'t>> {
    let object = node
        .child_by_field_name("object")
        .filter(|object| kind_of(object) == "identifier")?;
    // A target, possibly inside a tuple or list target, of an assignment
    // that may be the value of another (chained), of one statement.
    let mut child = node;
    let mut parent = parents.next()?;
    while matches!(
        kind_of(parent),
        "pattern_list" | "tuple_pattern" | "list_pattern"
    ) {
        child = parent;
        parent = parents.next()?;
    }
    if kind_of(parent) != "assignment" || parent.child_by_field_name("left") != Some(child) {
        return None;
    }
    loop {
        child = parent;
        parent = parents.next()?;
        if kind_of(parent) != "assignment" || parent.child_by_field_name("right") != Some(child) {
            break;
        }
    }
    if kind_of(parent) != "expression_statement" {
        return None;
    }
    let method = parents.find(|parent| {
        matches!(
            kind_of(parent),
            "function_definition" | "class_definition" | "lambda" | "module"
        )
    })?;
    if kind_of(method) != "function_definition" {
        return None;
    }
    let mut owner = parents.next()?;
    if kind_of(owner) == "decorated_definition" {
        let mut cursor = owner.walk();
        let is_static = owner
            .children(&mut cursor)
            .filter(|child| kind_of(child) == "decorator")
            .filter_map(|decorator| node_text(decorator, content))
            .any(|decorator| decorator.trim_start_matches('@').trim() == "staticmethod");
        if is_static {
            return None;
        }
        owner = parents.next()?;
    }
    let class = parents
        .next()
        .filter(|class| kind_of(class) == "class_definition")?;
    if kind_of(owner) != "block" {
        return None;
    }
    // The receiver is the method's first parameter, whatever its name.
    let receiver = method
        .child_by_field_name("parameters")?
        .named_child(0)
        .and_then(|parameter| match kind_of(parameter) {
            "identifier" => Some(parameter),
            "typed_parameter" => parameter.named_child(0),
            _ => None,
        })?;
    let receiver = node_text(receiver, content)?;
    (node_text(object, content) == Some(receiver)).then(|| InstanceAttribute {
        class,
        in_init: method
            .child_by_field_name("name")
            .and_then(|name| node_text(name, content))
            == Some("__init__"),
    })
}

/// The instance attribute names `class`'s `__init__` declares
/// ([`instance_attribute`]): another method's assignment of one of these
/// names is no declaration, wherever the method sits.
pub(in crate::signatures) fn init_attribute_names(
    class: Node<'_>,
    content: &str,
) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    // Depth first, with the path from `class` to each node.
    let mut path = vec![class];
    let mut cursor = class.walk();
    let mut descended = cursor.goto_first_child();
    while path.len() > 1 || descended {
        if descended {
            let node = cursor.node();
            if kind_of(node) == "attribute"
                && instance_attribute(node, parents_of(node, &path), content)
                    .is_some_and(|attribute| attribute.class == class && attribute.in_init)
                && let Some(name) = node
                    .child_by_field_name("attribute")
                    .and_then(|name| node_text(name, content))
            {
                names.insert(name.to_owned());
            }
            path.push(node);
            descended = cursor.goto_first_child();
            continue;
        }
        // Up to the next sibling of the nearest node that has one.
        loop {
            path.pop();
            if cursor.goto_next_sibling() {
                descended = true;
                break;
            }
            if !cursor.goto_parent() || path.len() <= 1 {
                return names;
            }
        }
    }
    names
}

/// The node that spans a declaration as written. Some grammars wrap the
/// declaration node in a node that holds its header: C++ and CUDA put
/// `template <…>` in a `template_declaration` around the function, class or
/// alias, and Python puts the `@decorator` lines in a `decorated_definition`
/// around the `def` or `class`. The wrapper starts where the declaration is
/// read from (a doc comment sits above the header), so its range is the
/// declaration's; the name node still places `line`. `parents` is the node's
/// nearest-first parent chain, which a traversal already knows.
pub(in crate::signatures) fn declaration_extent_from_parents<'t>(
    node: Node<'t>,
    parents: impl Iterator<Item = Node<'t>> + Clone,
) -> Node<'t> {
    // A data member is read from its field declaration: its modifiers and
    // type come before its name.
    if let Some(field) = member_field(node, parents.clone()) {
        return field;
    }
    parents
        .take_while(|parent| {
            matches!(
                kind_of(parent),
                "template_declaration" | "decorated_definition"
            )
        })
        .last()
        .unwrap_or(node)
}

fn modifier_words<'c>(node: Node<'_>, content: &'c str) -> Vec<&'c str> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|child| matches!(kind_of(child), "modifiers" | "modifier"))
        .filter_map(|child| node_text(child, content))
        .flat_map(str::split_whitespace)
        .collect()
}

/// Java `static final`, C# `const` / `static readonly`, and C++ `static`
/// `const` / `constexpr` fields.
fn is_constant_field(node: Node<'_>, content: &str) -> bool {
    let words = modifier_words(node, content);
    let has = |word: &str| words.contains(&word);
    let mut cursor = node.walk();
    let static_storage = node
        .children(&mut cursor)
        .filter(|child| kind_of(child) == "storage_class_specifier")
        .any(|child| node_text(child, content) == Some("static"));
    has("const")
        || (has("static") && (has("final") || has("readonly")))
        || (static_storage && has_const_qualifier(node, content))
}

fn has_const_qualifier(node: Node<'_>, content: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|child| kind_of(child) == "type_qualifier")
        .filter_map(|child| node_text(child, content))
        .any(|text| matches!(text, "const" | "constexpr"))
}

/// A declaration whose declarator is a function ([`is_function_declarator`]).
fn is_function_prototype(node: Node<'_>) -> bool {
    node.child_by_field_name("declarator")
        .is_some_and(is_function_declarator)
}

/// A declarator that declares a function (through return-type pointer or
/// reference wrappers); `int (*fp)(int)` is a function-pointer variable.
fn is_function_declarator(declarator: Node<'_>) -> bool {
    let mut current = Some(declarator);
    while let Some(declarator) = current {
        match kind_of(declarator) {
            "function_declarator" => {
                return declarator
                    .child_by_field_name("declarator")
                    .is_some_and(|inner| kind_of(inner) != "parenthesized_declarator");
            }
            "pointer_declarator" | "reference_declarator" => {
                let mut cursor = declarator.walk();
                current = declarator.child_by_field_name("declarator").or_else(|| {
                    declarator
                        .named_children(&mut cursor)
                        .find(|child| kind_of(child).ends_with("_declarator"))
                });
            }
            _ => return false,
        }
    }
    false
}

/// Identifier kinds that end a declarator chain.
fn is_declarator_leaf(kind: &str) -> bool {
    matches!(
        kind,
        "identifier" | "field_identifier" | "type_identifier" | "destructor_name" | "operator_name"
    )
}

/// The declared identifier of a (possibly nested) declarator: through
/// pointer/reference/function/array declarators and C++ qualified names
/// (`Engine::execute` yields `execute`).
fn declarator_name(node: Node<'_>) -> Option<Node<'_>> {
    let mut current = node;
    for _ in 0..8 {
        let next = if kind_of(current) == "qualified_identifier" {
            current.child_by_field_name("name")
        } else {
            current.child_by_field_name("declarator").or_else(|| {
                let mut cursor = current.walk();
                // `reference_declarator` (C++ `T& f()`) holds its inner
                // declarator as an unnamed child.
                current.named_children(&mut cursor).find(|child| {
                    matches!(
                        kind_of(child),
                        "variable_declaration" | "variable_declarator"
                    ) || kind_of(child).ends_with("_declarator")
                        || (kind_of(current) == "reference_declarator"
                            && is_declarator_leaf(kind_of(child)))
                })
            })
        };
        match next {
            Some(child) if is_declarator_leaf(kind_of(child)) => return Some(child),
            Some(child) => current = child,
            None => break,
        }
    }
    current
        .child_by_field_name("name")
        .or_else(|| {
            let mut cursor = current.walk();
            current
                .named_children(&mut cursor)
                .find(|child| kind_of(child) == "identifier")
        })
        .filter(|name| matches!(kind_of(name), "identifier" | "field_identifier"))
}
