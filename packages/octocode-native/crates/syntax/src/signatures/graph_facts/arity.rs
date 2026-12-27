//! Structural arity of declarations and call sites, per grammar. Read list
//! structure, never commas in rendered source: nested expressions,
//! annotations and comments do not change the number of parameters/arguments.
//! A shape this module does not model returns `None` (the filter then keeps
//! every same-name candidate).
use octocode_engine::graph::GraphArity;
use tree_sitter::Node;

#[derive(Clone, Copy)]
enum Grammar {
    Java,
    Python,
    #[cfg(feature = "tree-sitter-scala")]
    Scala,
    #[cfg(feature = "tree-sitter-c-sharp")]
    CSharp,
    #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
    Cpp,
}

impl Grammar {
    /// C and `.h` are left out: an empty C parameter list leaves the
    /// arguments unspecified, and `.h` may be either language.
    fn of(extension: &str) -> Option<Self> {
        Some(match extension {
            "java" => Self::Java,
            "py" | "pyi" => Self::Python,
            #[cfg(feature = "tree-sitter-scala")]
            "scala" | "sc" | "sbt" => Self::Scala,
            #[cfg(feature = "tree-sitter-c-sharp")]
            "cs" => Self::CSharp,
            #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
            "cpp" | "hpp" | "cc" | "cxx" | "hh" | "hxx" | "inl" | "ipp" | "tpp" | "cppm"
            | "ixx" | "cu" | "cuh" => Self::Cpp,
            _ => return None,
        })
    }
}

/// Parameters in source order: required, then defaulted, then one variadic.
/// Any other order is a shape the arity cannot express.
#[derive(Default)]
struct Tally(GraphArity);

impl Tally {
    fn required(&mut self) -> Option<()> {
        if self.0.variadic || self.0.optional != 0 {
            return None;
        }
        self.0.required = self.0.required.checked_add(1)?;
        Some(())
    }

    fn optional(&mut self) -> Option<()> {
        if self.0.variadic {
            return None;
        }
        self.0.optional = self.0.optional.checked_add(1)?;
        Some(())
    }

    fn variadic(&mut self) -> Option<()> {
        (!self.0.variadic).then(|| self.0.variadic = true)
    }
}

fn clean_list<'t>(node: Node<'t>, field: &str, kind: &str) -> Option<Node<'t>> {
    let list = node.child_by_field_name(field)?;
    (list.kind() == kind && !list.has_error() && !list.is_missing()).then_some(list)
}

pub(super) fn declaration(node: Node<'_>, extension: &str, content: &str) -> Option<GraphArity> {
    match Grammar::of(extension)? {
        Grammar::Java => java_declaration(node),
        Grammar::Python => python_declaration(node, content),
        #[cfg(feature = "tree-sitter-scala")]
        Grammar::Scala => scala_declaration(node),
        #[cfg(feature = "tree-sitter-c-sharp")]
        Grammar::CSharp => csharp_declaration(node, content),
        #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
        Grammar::Cpp => cpp_declaration(node, content),
    }
}

pub(super) fn invocation(node: Node<'_>, extension: &str) -> Option<u32> {
    let (kind, list_kind) = match Grammar::of(extension)? {
        Grammar::Java => ("method_invocation", "argument_list"),
        Grammar::Python => ("call", "argument_list"),
        #[cfg(feature = "tree-sitter-scala")]
        Grammar::Scala => ("call_expression", "arguments"),
        #[cfg(feature = "tree-sitter-c-sharp")]
        Grammar::CSharp => ("invocation_expression", "argument_list"),
        #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
        Grammar::Cpp => ("call_expression", "argument_list"),
    };
    if node.kind() != kind {
        return None;
    }
    // `f(a)(b)`: the outer list belongs to the result of `f(a)`.
    if node
        .child_by_field_name("function")
        .is_some_and(|callee| callee.kind() == "call_expression")
    {
        return None;
    }
    let list = clean_list(node, "arguments", list_kind)?;
    let mut cursor = list.walk();
    let mut count = 0_u32;
    for argument in list.named_children(&mut cursor).filter(|n| !n.is_extra()) {
        // `f(args...)`, `f(*xs)`, `f(**kw)`, `f(xs: _*)` expand to an
        // unknown number of arguments.
        if matches!(
            argument.kind(),
            "parameter_pack_expansion" | "list_splat" | "dictionary_splat" | "vararg"
        ) {
            return None;
        }
        count = count.checked_add(1)?;
    }
    Some(count)
}

/// `def f(a, b=1, *rest, k, **kw)`: parameters after `*`, a bare `*` or
/// `**` can be passed by keyword in any number, so they only make the list
/// variadic. A method's leading `self`/`cls` is the receiver unless
/// `@staticmethod`.
fn python_declaration(node: Node<'_>, content: &str) -> Option<GraphArity> {
    if node.kind() != "function_definition" {
        return None;
    }
    let list = clean_list(node, "parameters", "parameters")?;
    let mut tally = Tally::default();
    let mut cursor = list.walk();
    for (index, child) in list
        .named_children(&mut cursor)
        .filter(|c| !c.is_extra())
        .enumerate()
    {
        if tally.0.variadic {
            break;
        }
        match child.kind() {
            "positional_separator" => {}
            "identifier" | "typed_parameter" if !contains_splat(child) => {
                if index == 0
                    && is_method(node)
                    && matches!(content.get(child.byte_range()), Some("self" | "cls"))
                {
                    tally.0.receiver = true;
                }
                tally.required()?;
            }
            "default_parameter" | "typed_default_parameter" => tally.optional()?,
            "keyword_separator" | "list_splat_pattern" | "dictionary_splat_pattern" => {
                tally.0.variadic = true;
            }
            "typed_parameter" => tally.0.variadic = true,
            _ => return None,
        }
    }
    if tally.0.receiver && decorated_with(node, content, |name| name == "staticmethod") {
        tally.0.receiver = false;
    }
    Some(tally.0)
}

fn contains_splat(parameter: Node<'_>) -> bool {
    let mut cursor = parameter.walk();
    parameter.named_children(&mut cursor).any(|child| {
        matches!(
            child.kind(),
            "list_splat_pattern" | "dictionary_splat_pattern"
        )
    })
}

/// The function is defined directly in a class body.
fn is_method(node: Node<'_>) -> bool {
    let mut parent = node.parent();
    if let Some(wrapper) = parent.filter(|p| p.kind() == "decorated_definition") {
        parent = wrapper.parent();
    }
    parent
        .filter(|body| body.kind() == "block")
        .and_then(|body| body.parent())
        .is_some_and(|owner| owner.kind() == "class_definition")
}

/// Whether a decorator of `node` names (bare or dotted, ignoring a call's
/// arguments) something `test` accepts by its last segment.
fn decorated_with(node: Node<'_>, content: &str, test: impl Fn(&str) -> bool) -> bool {
    let Some(wrapper) = node.parent().filter(|p| p.kind() == "decorated_definition") else {
        return false;
    };
    let mut cursor = wrapper.walk();
    wrapper
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "decorator")
        .filter_map(|decorator| content.get(decorator.byte_range()))
        .map(|text| text.trim_start_matches('@').trim())
        .any(|text| {
            let head = text.split('(').next().unwrap_or(text).trim();
            test(head.rsplit('.').next().unwrap_or(head))
        })
}

/// A Python function stub `@overload def f(a): ...`: the implementation
/// below it is the one definition.
pub(super) fn is_overload_stub(node: Node<'_>, extension: &str, content: &str) -> bool {
    matches!(Grammar::of(extension), Some(Grammar::Python))
        && node.kind() == "function_definition"
        && decorated_with(node, content, |name| name == "overload")
}

/// `def f(a: Int, b: Int = 2, r: Int*)`. One parameter list only: curried
/// and implicit lists, and a def with no list at all (`def items = xs`,
/// which `items(0)` may index), state nothing.
#[cfg(feature = "tree-sitter-scala")]
fn scala_declaration(node: Node<'_>) -> Option<GraphArity> {
    if !matches!(node.kind(), "function_definition" | "function_declaration") {
        return None;
    }
    let mut walker = node.walk();
    let mut lists = node.children_by_field_name("parameters", &mut walker);
    let list = lists.next()?;
    if lists.next().is_some() || list.kind() != "parameters" || list.has_error() {
        return None;
    }
    let mut tally = Tally::default();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor).filter(|c| !c.is_extra()) {
        if child.kind() != "parameter" {
            return None;
        }
        if child
            .child_by_field_name("type")
            .is_some_and(|ty| ty.kind() == "repeated_parameter_type")
        {
            tally.variadic()?;
        } else if child.child_by_field_name("default_value").is_some() {
            tally.optional()?;
        } else {
            tally.required()?;
        }
    }
    Some(tally.0)
}

fn java_declaration(node: Node<'_>) -> Option<GraphArity> {
    if !matches!(
        node.kind(),
        "method_declaration" | "constructor_declaration"
    ) {
        return None;
    }
    let list = clean_list(node, "parameters", "formal_parameters")?;
    let mut tally = Tally::default();
    let mut cursor = list.walk();
    for child in list.named_children(&mut cursor).filter(|c| !c.is_extra()) {
        match child.kind() {
            "receiver_parameter" if tally.0.required == 0 && !tally.0.variadic => {}
            "formal_parameter" => tally.required()?,
            "spread_parameter" => tally.variadic()?,
            _ => return None,
        }
    }
    Some(tally.0)
}

/// `params T[] rest` is the bare token `params` followed by its type and
/// name (no `parameter` node); `= value` makes a parameter optional; a
/// leading `this` modifier makes an extension method's receiver.
#[cfg(feature = "tree-sitter-c-sharp")]
fn csharp_declaration(node: Node<'_>, content: &str) -> Option<GraphArity> {
    if !matches!(
        node.kind(),
        "method_declaration" | "constructor_declaration" | "local_function_statement"
    ) {
        return None;
    }
    let list = clean_list(node, "parameters", "parameter_list")?;
    let mut tally = Tally::default();
    let mut cursor = list.walk();
    for (index, child) in list
        .children(&mut cursor)
        .filter(|c| !c.is_extra())
        .enumerate()
    {
        match child.kind() {
            "(" | ")" | "," | "attribute_list" => {}
            "params" => {
                tally.variadic()?;
                break;
            }
            "parameter" => {
                let mut inner = child.walk();
                let mut parts = child.children(&mut inner);
                if parts.any(|part| part.kind() == "=") {
                    tally.optional()?;
                } else {
                    tally.required()?;
                }
                if index <= 1 && first_modifier_is_this(child, content) {
                    tally.0.receiver = true;
                }
            }
            _ => return None,
        }
    }
    Some(tally.0)
}

#[cfg(feature = "tree-sitter-c-sharp")]
fn first_modifier_is_this(parameter: Node<'_>, content: &str) -> bool {
    let mut cursor = parameter.walk();
    parameter
        .named_children(&mut cursor)
        .find(|child| child.kind() == "modifier")
        .and_then(|modifier| content.get(modifier.byte_range()))
        == Some("this")
}

/// The `function_declarator` a function or prototype declares, reached
/// through pointer and reference declarators. A name in parentheses is a
/// function pointer, and several declarators share one declaration: neither
/// is one function.
#[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
fn function_declarator(node: Node<'_>) -> Option<Node<'_>> {
    if !matches!(
        node.kind(),
        "function_definition" | "declaration" | "field_declaration"
    ) {
        return None;
    }
    let mut cursor = node.walk();
    if node
        .children_by_field_name("declarator", &mut cursor)
        .count()
        != 1
    {
        return None;
    }
    let mut declarator = node.child_by_field_name("declarator")?;
    while declarator.kind() != "function_declarator" {
        declarator = declarator.child_by_field_name("declarator")?;
    }
    (declarator.child_by_field_name("declarator")?.kind() != "parenthesized_declarator")
        .then_some(declarator)
}

/// `(void)` is no parameter. `= value` makes a parameter optional; `...`
/// (bare or after a type) is variadic.
#[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
fn cpp_declaration(node: Node<'_>, content: &str) -> Option<GraphArity> {
    let list = clean_list(function_declarator(node)?, "parameters", "parameter_list")?;
    let mut tally = Tally::default();
    let mut cursor = list.walk();
    let children: Vec<_> = list
        .children(&mut cursor)
        .filter(|c| !c.is_extra())
        .collect();
    let named: Vec<_> = children.iter().filter(|c| c.is_named()).collect();
    if let [only] = named.as_slice()
        && only.kind() == "parameter_declaration"
        && only.child_by_field_name("declarator").is_none()
        && only.child_by_field_name("type").is_some_and(|ty| {
            ty.kind() == "primitive_type" && content.get(ty.byte_range()) == Some("void")
        })
    {
        return Some(tally.0);
    }
    for child in children {
        match child.kind() {
            "(" | ")" | "," => {}
            "parameter_declaration" => tally.required()?,
            "optional_parameter_declaration" => tally.optional()?,
            "variadic_parameter_declaration" | "..." => tally.variadic()?,
            _ => return None,
        }
    }
    Some(tally.0)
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
