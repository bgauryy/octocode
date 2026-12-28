//! Registry-owned call observations and the lookup premise their syntax supports.

use crate::signatures::node_kinds::kind_of;
use tree_sitter::Node;

use octocode_engine::graph::{GraphCallBinding, GraphCallBoundary};

use super::nodes::{call_callee, is_call_node, node_text};

#[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
pub(super) mod cfamily;

#[derive(Clone, Copy)]
pub(crate) enum CallAdapter {
    Ordinary,
    Direct,
    /// Ordinary calls plus a bare `@decorator`, applied to its definition.
    Python,
    Java,
    #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
    CFamily,
    #[cfg(feature = "tree-sitter-c-sharp")]
    CSharp,
    #[cfg(feature = "tree-sitter-scala")]
    Scala,
    /// A branch-and-link, call or jump to a label.
    #[cfg(feature = "tree-sitter-asm")]
    Asm,
}

pub(super) struct SyntaxCall<'tree> {
    pub callee: String,
    pub name_token: Option<Node<'tree>>,
    pub kind: &'static str,
    pub binding: GraphCallBinding,
}

impl CallAdapter {
    pub(super) fn observe<'tree>(
        self,
        node: Node<'tree>,
        content: &str,
    ) -> Option<SyntaxCall<'tree>> {
        match (self, kind_of(node)) {
            #[cfg(feature = "tree-sitter-asm")]
            (Self::Asm, "instruction") => asm_branch(node, content),
            (Self::Java, "object_creation_expression") => {
                let mut call = named_construction(node, content);
                let mut cursor = node.walk();
                // A qualified instance creation (`outer.new Inner`) needs the
                // receiver's type, which this syntax observation does not establish.
                if node
                    .children(&mut cursor)
                    .take_while(|child| kind_of(child) != "new")
                    .any(|child| child.is_named() && kind_of(child) != "comment")
                {
                    call.binding = GraphCallBinding::Unassessed {
                        reason: GraphCallBoundary::UnsupportedConstructorForm,
                    };
                }
                Some(call)
            }
            (Self::Java, "explicit_constructor_invocation") => Some(boundary(
                node,
                content,
                &["this", "super"],
                GraphCallBoundary::ConstructorDelegation,
            )),
            // A conditional or null-forgiving access reads the same receiver.
            #[cfg(feature = "tree-sitter-c-sharp")]
            (Self::CSharp, "invocation_expression") => {
                let (callee, name_token) = call_callee(node, content)?;
                Some(SyntaxCall {
                    callee: callee.replace("?.", ".").replace("!.", "."),
                    name_token: Some(name_token),
                    kind: "calls",
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            #[cfg(feature = "tree-sitter-c-sharp")]
            (Self::CSharp, "object_creation_expression") => Some(named_construction(node, content)),
            #[cfg(feature = "tree-sitter-c-sharp")]
            (Self::CSharp, "constructor_initializer") => Some(boundary(
                node,
                content,
                &["this", "base"],
                GraphCallBoundary::ConstructorDelegation,
            )),
            #[cfg(feature = "tree-sitter-c-sharp")]
            (Self::CSharp, "implicit_object_creation_expression") => Some(boundary(
                node,
                content,
                &["new"],
                GraphCallBoundary::TargetTypeUnavailable,
            )),
            #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
            (Self::CFamily, "new_expression") => {
                let mut call = named_construction(node, content);
                if node.child_by_field_name("placement").is_some()
                    || node.child_by_field_name("declarator").is_some()
                {
                    call.binding = GraphCallBinding::Unassessed {
                        reason: GraphCallBoundary::UnsupportedConstructorForm,
                    };
                }
                Some(call)
            }
            #[cfg(any(feature = "tree-sitter-cpp", feature = "tree-sitter-cuda"))]
            (Self::CFamily, "call_expression") => {
                let (callee, name_token) = node
                    .child_by_field_name("function")
                    .and_then(|function| cfamily::callee(function, content))
                    .or_else(|| {
                        call_callee(node, content)
                            .map(|(label, token)| (label.replace("->", "."), token))
                    })?;
                Some(SyntaxCall {
                    callee,
                    name_token: Some(name_token),
                    kind: "calls",
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            // `new K(a)(b)` is one construction, at its outermost application.
            #[cfg(feature = "tree-sitter-scala")]
            (Self::Scala, "instance_expression") => {
                (!scala_applied(node)).then(|| scala_construction(node, content))
            }
            #[cfg(feature = "tree-sitter-scala")]
            (Self::Scala, "infix_expression") => {
                let (callee, name_token) = super::nodes::scala_infix_callee(node, content)?;
                Some(SyntaxCall {
                    callee,
                    name_token: Some(name_token),
                    kind: "calls",
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            #[cfg(feature = "tree-sitter-scala")]
            (Self::Scala, "call_expression") => {
                if let Some(instance) = super::nodes::scala_applied_function(node)
                    .filter(|function| kind_of(function) == "instance_expression")
                {
                    return (!scala_applied(node)).then(|| scala_construction(instance, content));
                }
                let (callee, name_token) = super::nodes::scala_call_callee(node, content)?;
                Some(SyntaxCall {
                    callee,
                    name_token: Some(name_token),
                    kind: "calls",
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            (Self::Direct, kind) => {
                // Do not descend into computed callees. In particular a PHP
                // variable-function call, an expanded shell command and a
                // Kotlin member call do not name a bare local function.
                let target = match kind {
                    "command" => {
                        if let Some(name) = node.child_by_field_name("name") {
                            name.named_child(0).filter(|n| kind_of(*n) == "word")?
                        } else {
                            node.child_by_field_name("command_name").filter(|n| {
                                kind_of(*n) == "command_name" && n.named_child_count() == 0
                            })?
                        }
                    }
                    "function_call_expression" => node
                        .child_by_field_name("function")
                        .filter(|n| kind_of(*n) == "name")?,
                    "call_expression" => node
                        .named_child(0)
                        .filter(|n| kind_of(*n) == "identifier")?,
                    _ => return None,
                };
                let callee = super::nodes::compact_identifier(node_text(target, content)?)?;
                Some(SyntaxCall {
                    callee,
                    name_token: Some(target),
                    kind: "calls",
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            (Self::Python, "decorator") => python_decorator(node, content),
            _ if is_call_node(kind_of(node)) => {
                let (callee, name_token) = call_callee(node, content)?;
                Some(SyntaxCall {
                    callee,
                    name_token: Some(name_token),
                    // A Rust `name!(..)` expands a macro: it never calls a
                    // function of that name, which lives in another namespace.
                    kind: if kind_of(node) == "macro_invocation" {
                        "expands"
                    } else {
                        "calls"
                    },
                    binding: GraphCallBinding::SyntaxLookup,
                })
            }
            _ => None,
        }
    }
}

/// `@name` / `@pkg.name` calls that name with the definition below it when
/// the enclosing scope runs; `@name(..)` is an ordinary call already.
fn python_decorator<'tree>(node: Node<'tree>, content: &str) -> Option<SyntaxCall<'tree>> {
    let expression = node.named_child(0)?;
    let name_token = match kind_of(expression) {
        "identifier" => expression,
        "attribute" => expression.child_by_field_name("attribute")?,
        _ => return None,
    };
    let callee: String = node_text(expression, content)?.split_whitespace().collect();
    Some(SyntaxCall {
        callee,
        name_token: Some(name_token),
        kind: "decorates",
        binding: GraphCallBinding::SyntaxLookup,
    })
}

/// Whether `node` is the function of an enclosing application.
#[cfg(feature = "tree-sitter-scala")]
fn scala_applied(node: Node<'_>) -> bool {
    node.parent().is_some_and(|parent| {
        kind_of(parent) == "call_expression" && parent.child_by_field_name("function") == Some(node)
    })
}

/// `new T(..)`, `new T[A](..)`, `new a.T { .. }`: constructs `T`.
#[cfg(feature = "tree-sitter-scala")]
fn scala_construction<'tree>(instance: Node<'tree>, content: &str) -> SyntaxCall<'tree> {
    let mut cursor = instance.walk();
    let ty = instance.named_children(&mut cursor).find(|child| {
        matches!(
            kind_of(child),
            "type_identifier" | "generic_type" | "stable_type_identifier"
        )
    });
    match ty.and_then(|ty| type_name(ty, content, 0)) {
        Some((callee, token)) => SyntaxCall {
            callee,
            name_token: Some(token),
            kind: "constructs",
            binding: GraphCallBinding::ConstructedType,
        },
        None => boundary(
            instance,
            content,
            &["new"],
            GraphCallBoundary::UnsupportedConstructorForm,
        ),
    }
}

fn named_construction<'tree>(node: Node<'tree>, content: &str) -> SyntaxCall<'tree> {
    if let Some(ty) = node.child_by_field_name("type")
        && let Some((name, token)) = type_name(ty, content, 0)
    {
        SyntaxCall {
            callee: name,
            name_token: Some(token),
            kind: "constructs",
            binding: GraphCallBinding::ConstructedType,
        }
    } else {
        boundary(
            node,
            content,
            &["new"],
            GraphCallBoundary::UnsupportedConstructorForm,
        )
    }
}

fn boundary<'tree>(
    node: Node<'tree>,
    content: &str,
    keywords: &[&str],
    reason: GraphCallBoundary,
) -> SyntaxCall<'tree> {
    let mut cursor = node.walk();
    let token = node
        .children(&mut cursor)
        .find(|child| !child.is_missing() && keywords.contains(&kind_of(child)));
    SyntaxCall {
        // The grammar's observed construction keyword is a label, never a lookup target.
        callee: token
            .and_then(|token| node_text(token, content))
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| node_text(node, content).unwrap_or_default())
            .to_owned(),
        name_token: token,
        kind: "constructs",
        binding: GraphCallBinding::Unassessed { reason },
    }
}

/// Only name-shaped type nodes are admitted. Type arguments are a separate
/// grammar child and never become target spelling or a fallback argument name.
fn type_name<'tree>(node: Node<'tree>, content: &str, depth: u8) -> Option<(String, Node<'tree>)> {
    if depth >= 32 || node.is_missing() || node.is_error() {
        return None;
    }
    match kind_of(node) {
        "identifier" | "type_identifier" | "namespace_identifier" => node_text(node, content)
            .filter(|name| !name.is_empty())
            .map(|name| (name.to_owned(), node)),
        "template_type" => type_name(node.child_by_field_name("name")?, content, depth + 1),
        "generic_type" | "generic_name" => {
            let mut cursor = node.walk();
            let name = node.named_children(&mut cursor).find(|child| {
                !matches!(
                    kind_of(child),
                    "type_arguments"
                        | "type_argument_list"
                        | "annotation"
                        | "marker_annotation"
                        | "comment"
                )
            })?;
            type_name(name, content, depth + 1)
        }
        "qualified_identifier"
        | "qualified_name"
        | "scoped_type_identifier"
        | "stable_type_identifier"
        | "stable_identifier" => {
            let separator = if kind_of(node) == "qualified_identifier" {
                "::"
            } else {
                "."
            };
            let mut cursor = node.walk();
            let mut parts = Vec::new();
            let mut token = None;
            for child in node.named_children(&mut cursor) {
                if matches!(
                    kind_of(child),
                    "comment" | "annotation" | "marker_annotation"
                ) {
                    continue;
                }
                let (name, selected) = type_name(child, content, depth + 1)?;
                parts.push(name);
                token = Some(selected);
            }
            token.map(|token| {
                let mut label = parts.join(separator);
                if separator == "::" && node.child(0).is_some_and(|child| kind_of(child) == "::") {
                    label.insert_str(0, "::");
                }
                (label, token)
            })
        }
        _ => None,
    }
}

/// Mnemonics that transfer control to the label they name: ARM/RISC-V
/// `bl`/`b`/`jal`/`j`, x86 `call`/`callq`/`jmp`/`jmpq`.
#[cfg(feature = "tree-sitter-asm")]
const ASM_BRANCHES: &[&str] = &["bl", "b", "call", "callq", "jmp", "jmpq", "jal", "j"];

/// Whether `name` (case-insensitive) names an x86/x86-64, ARM/AArch64, or
/// RISC-V architectural register (so indirect jumps/calls like `call rax` or
/// `jal ra, target` never treat a register as a symbol call).
#[cfg(feature = "tree-sitter-asm")]
fn is_asm_register(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "rax"
            | "rbx"
            | "rcx"
            | "rdx"
            | "rsi"
            | "rdi"
            | "rbp"
            | "rsp"
            | "rip"
            | "eax"
            | "ebx"
            | "ecx"
            | "edx"
            | "esi"
            | "edi"
            | "ebp"
            | "esp"
            | "eip"
            | "ax"
            | "bx"
            | "cx"
            | "dx"
            | "si"
            | "di"
            | "bp"
            | "sp"
            | "al"
            | "bl"
            | "cl"
            | "dl"
            | "ah"
            | "bh"
            | "ch"
            | "dh"
            | "sil"
            | "dil"
            | "bpl"
            | "spl"
            | "lr"
            | "pc"
            | "fp"
            | "ip"
            | "xzr"
            | "wzr"
            | "zero"
            | "ra"
            | "gp"
            | "tp"
    ) {
        return true;
    }
    // r0..r15 (+ d/w/b suffixes), x0..x30, w0..w30, t0..t6, s0..s11, a0..a7
    let check_range = |prefix: &str, max: u8, allow_suffix: bool| -> bool {
        let Some(rest) = lower.strip_prefix(prefix) else {
            return false;
        };
        let digits = if allow_suffix {
            rest.trim_end_matches(['d', 'w', 'b'])
        } else {
            rest
        };
        !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && digits.parse::<u8>().is_ok_and(|n| n <= max)
    };
    check_range("r", 15, true)
        || check_range("x", 30, false)
        || check_range("w", 30, false)
        || check_range("t", 6, false)
        || check_range("s", 11, false)
        || check_range("a", 7, false)
}

#[cfg(feature = "tree-sitter-asm")]
fn text_is_asm_register(text: &str) -> bool {
    text.starts_with('%') || is_asm_register(text)
}

/// `bl greet`, `call greet@PLT`, `jal ra, target_fn`, `jmp .loop`: a call to
/// the label operand. A register (`call rax`, `call %rax`), immediate, or
/// indirect operand names no symbol label.
#[cfg(feature = "tree-sitter-asm")]
fn asm_branch<'tree>(node: Node<'tree>, content: &str) -> Option<SyntaxCall<'tree>> {
    let mnemonic_node = node.child_by_field_name("kind")?;
    let mnemonic = content
        .get(mnemonic_node.byte_range())?
        .to_ascii_lowercase();
    if !ASM_BRANCHES.contains(&mnemonic.as_str()) {
        return None;
    }
    let mut cursor = node.walk();
    let operands: Vec<Node<'tree>> = node
        .named_children(&mut cursor)
        .filter(|child| {
            child.id() != mnemonic_node.id()
                && matches!(kind_of(*child), "ident" | "meta_ident" | "reg")
        })
        .collect();
    let operand = match operands.as_slice() {
        [single] => *single,
        // Two-operand RISC-V `jal rd, target_fn`: first is the link register,
        // second is the target label.
        [first, second] if mnemonic == "jal" => {
            let first_text = content.get(first.byte_range())?.trim();
            if !text_is_asm_register(first_text) {
                return None;
            }
            *second
        }
        _ => return None,
    };
    let text = content.get(operand.byte_range())?.trim();
    if text_is_asm_register(text) {
        return None;
    }
    let name = text
        .strip_suffix("@PLT")
        .or_else(|| text.strip_suffix("@plt"))
        .unwrap_or(text);
    let is_label = !name.is_empty()
        && !name.starts_with(['*', '$', '%', '#', '(', '-'])
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'));
    is_label.then(|| SyntaxCall {
        callee: name.to_owned(),
        name_token: Some(operand),
        kind: "calls",
        binding: GraphCallBinding::SyntaxLookup,
    })
}
